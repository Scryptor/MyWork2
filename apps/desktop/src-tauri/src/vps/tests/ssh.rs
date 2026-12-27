#![allow(clippy::unwrap_used)]

use super::super::{
    Controller, Network, Phase, Profile, Remote, Route, agent,
    keys::{self, Credential},
    locked, secrets,
    ssh::{self, SshTarget},
};
use super::maintenance_entry::workstation;
use russh::{Channel, ChannelId};
use russh::{
    keys::{Algorithm, PrivateKey},
    server,
};
use russh_sftp::protocol::{
    Attrs, Data, FileAttributes, Handle, OpenFlags, SftpHandle, SftpString, Status, StatusCode,
};
use std::net::Ipv4Addr;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

mod tree;
use tree::Tree;

#[derive(Default)]
struct Renewal {
    reply: serde_json::Value,
    csr: Vec<u8>,
    steps: Vec<&'static str>,
}

#[derive(Clone, Default)]
struct Server {
    passwords: Arc<AtomicUsize>,
    scripts: Arc<AtomicUsize>,
    busy_once: Arc<std::sync::atomic::AtomicBool>,
    start_status: Arc<Mutex<Option<Vec<u8>>>>,
    staging_inspection: Arc<Mutex<Option<Vec<u8>>>>,
    start_result: Arc<Mutex<Option<Vec<u8>>>>,
    starts: Arc<Mutex<Vec<String>>>,
    cancels: Arc<AtomicUsize>,
    close_only_channel: Arc<std::sync::atomic::AtomicBool>,
    api: Arc<Mutex<std::collections::VecDeque<String>>>,
    diagnosis: Arc<Mutex<Option<Vec<u8>>>>,
    renewal: Arc<Mutex<Renewal>>,
    channels: Arc<Mutex<std::collections::HashMap<ChannelId, Channel<server::Msg>>>>,
    reject_sftp: Arc<std::sync::atomic::AtomicBool>,
    refuse_channel: Arc<std::sync::atomic::AtomicBool>,
    passwordless_sudo: Arc<std::sync::atomic::AtomicBool>,
    sftp: Files,
    subsystems: Arc<AtomicUsize>,
    tree: Arc<Mutex<Option<Tree>>>,
}

impl server::Handler for Server {
    type Error = russh::Error;

    async fn auth_password(
        &mut self,
        _: &str,
        password: &str,
    ) -> Result<server::Auth, Self::Error> {
        self.passwords.fetch_add(1, Ordering::SeqCst);
        Ok(if password == "valid-example" {
            server::Auth::Accept
        } else {
            server::Auth::reject()
        })
    }

    async fn auth_publickey(
        &mut self,
        _: &str,
        _: server::VerifiedPublicKey<'_>,
    ) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.channels.lock().await.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<server::Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if host == "127.0.0.1" && matches!(port, 8080 | 18080..=18089) {
            if self.refuse_channel.swap(false, Ordering::SeqCst) {
                reply.reject(russh::ChannelOpenFailure::ConnectFailed).await;
                return Ok(());
            }
            reply.accept().await;
            let response = self.api.lock().await.pop_front();
            tokio::spawn(async move {
                let mut stream = channel.into_stream();
                if let Some(response) = response {
                    let mut request = vec![];
                    while !request.ends_with(b"\r\n\r\n") && request.len() < 2048 {
                        request.push(stream.read_u8().await.unwrap());
                    }
                    let auth = response.starts_with("204") || response.starts_with("403");
                    if request.starts_with(if auth {
                        b"GET /api/v1/vps/access "
                    } else {
                        b"GET /api/v1/server-info "
                    }) && request.windows(13).any(|s| s == b"Bearer sample") == auth
                    {
                        stream
                            .write_all(format!("HTTP/1.1 {response}").as_bytes())
                            .await
                            .unwrap();
                    }
                    return;
                }
                let mut input = [0; 4];
                stream.read_exact(&mut input).await.unwrap();
                stream.write_all(&input).await.unwrap();
            });
        }
        Ok(())
    }

    async fn exec_request(
        &mut self,
        id: ChannelId,
        command: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if command == b"disconnect-test" {
            session.disconnect(russh::Disconnect::ByApplication, "test", "en")?;
            return Ok(());
        }
        let command = command.to_owned();
        let passwordless_sudo = self.passwordless_sudo.load(Ordering::SeqCst);
        let scripts = self.scripts.clone();
        let busy_once = self.busy_once.clone();
        let start_status = self.start_status.clone();
        let staging_inspection = self.staging_inspection.clone();
        let start_result = self.start_result.clone();
        let starts = self.starts.clone();
        let cancels = self.cancels.clone();
        let close_only_channel = self.close_only_channel.clone();
        let diagnosis = self.diagnosis.clone();
        let renewal = self.renewal.clone();
        let tree = self.tree.lock().await.clone();
        session.channel_success(id)?;
        let channel = self.channels.lock().await.remove(&id).unwrap();
        let handle = session.handle();
        tokio::spawn(async move {
            if command.starts_with(b"sudo -k -S -p '' -- /usr/bin/python3 -I -B -c ")
                && let Some((_, offset)) = std::str::from_utf8(&command)
                    .unwrap()
                    .rsplit_once(" copy 12121212121212121212121212121212 ")
            {
                // Учитываем окно SSH и держим читающую сторону до кода выхода.
                let (mut input, writer) = channel.split();
                let mut auth = vec![];
                input.make_reader().read_to_end(&mut auth).await.unwrap();
                assert_eq!(auth, b"example-sudo\n");
                match offset {
                    "0" => {
                        writer.data_bytes(vec![b'x', 0xd1]).await.unwrap();
                        writer.close().await.unwrap();
                        return;
                    }
                    "2" => {
                        writer.data_bytes(vec![0x8f]).await.unwrap();
                        for _ in 0..65 {
                            writer.data_bytes(vec![b'a'; 32768]).await.unwrap();
                        }
                        writer.data_bytes(b"final\n".to_vec()).await.unwrap();
                        writer.exit_status(0).await.unwrap();
                        writer.close().await.unwrap();
                        return;
                    }
                    _ => panic!("Запрос с неверной позиции"),
                }
            }
            let mut input = vec![];
            channel.into_stream().read_to_end(&mut input).await.unwrap();
            let sudo = input == b"example-sudo\n" || input == b"valid-example\n";
            if sudo
                && let Some((_, tail)) =
                    std::str::from_utf8(&command).unwrap().rsplit_once(" copy ")
            {
                if tail.starts_with("14141414141414141414141414141414 ") {
                    handle.exit_status_request(id, 44).await.unwrap();
                    handle.close(id).await.unwrap();
                    return;
                }
                if tail.starts_with("15151515151515151515151515151515 ") {
                    handle.close(id).await.unwrap();
                    return;
                }
            }
            if sudo
                && command.starts_with(b"sudo -k -S -p '' -- /usr/bin/python3 -I -B -c ")
                && command.ends_with(b" copy 13131313131313131313131313131313 0")
            {
                handle.data(id, b"{\"message\":\"confirmed\",\"at_ms\":30,\"failed\":false,\"done\":true}\n".to_vec()).await.unwrap();
                handle.exit_status_request(id, 0).await.unwrap();
                handle.close(id).await.unwrap();
                return;
            }
            if command == b"journal-interrupted" {
                handle
                    .data(id, "часть ответа".as_bytes().to_vec())
                    .await
                    .unwrap();
                handle
                    .extended_data(id, 1, "ошибка службы".as_bytes().to_vec())
                    .await
                    .unwrap();
                handle.close(id).await.unwrap();
                return;
            }
            if command == b"journal-inspect" {
                handle
                    .extended_data(id, 1, b"warning\n\x1eMW {\"message\":\"ufw".to_vec())
                    .await
                    .unwrap();
                handle
                    .extended_data(
                        id,
                        1,
                        " status · код выхода 0\",\"failed\":false,\"success\":true}\n"
                            .as_bytes()
                            .to_vec(),
                    )
                    .await
                    .unwrap();
                handle.data(id, b"control".to_vec()).await.unwrap();
                handle.exit_status_request(id, 0).await.unwrap();
                handle.close(id).await.unwrap();
                return;
            }
            let (code, stdout, stderr) = match command.as_slice() {
                cmd if sudo
                    && tree.is_some()
                    && cmd.starts_with(b"sudo -k -S -p '' -- /usr/bin/python3 -I -B ")
                    && [
                        b"cleanup".as_slice(),
                        b"export_backup",
                        b"upgrade",
                        b"restart",
                    ]
                    .iter()
                    .any(|label| cmd.ends_with(label)) =>
                {
                    let reply = tree.unwrap().script(cmd).await;
                    if close_only_channel.load(Ordering::SeqCst) {
                        handle.close(id).await.unwrap();
                        return;
                    }
                    (0, reply, "")
                }
                cmd if sudo
                    && cmd.starts_with(
                        b"sudo -k -S -p '' -- /usr/bin/python3 -I -B -X mywork_journal=",
                    )
                    && (cmd.ends_with(b"vps.py cancel_export")
                        || cmd.ends_with(b"vps.py cleanup")) =>
                {
                    let label = std::str::from_utf8(cmd)
                        .unwrap()
                        .split_whitespace()
                        .last()
                        .unwrap();
                    starts.lock().await.push(label.into());
                    // Ранее загруженный скрипт понимает прежние аргументы.
                    (
                        0,
                        serde_json::to_vec(&serde_json::json!({
                            "ok":true,"install_id":"aa".repeat(16),"state":"active","busy":false,
                            "public":false,"free_bytes":3000,
                        }))
                        .unwrap(),
                        "",
                    )
                }
                b"test-sudo" => (1, input, "denied"),
                b"id -u" if input.is_empty() => (0, b"1000\n".to_vec(), ""),
                // Ранее выданный допуск не доказывает, что сработает новый вход.
                b"sudo -n -- true" if input.is_empty() => (0, vec![], ""),
                b"sudo -k -n -- true" if input.is_empty() && passwordless_sudo => (0, vec![], ""),
                b"sudo -k -n -- true" if input.is_empty() => (1, vec![], "a password is required"),
                b"sudo -k -S -p '' -- true" if sudo => (0, vec![], ""),
                cmd if cmd.starts_with(b"sudo -k -S -p '' -- /usr/bin/python3 -I -B .mw-")
                    && (cmd.ends_with(b"/vps.py start")
                        || cmd.ends_with(b"/vps.py start_private")
                        || cmd.ends_with(b"/vps.py activate")
                        || cmd.ends_with(b"/vps.py reset"))
                    && sudo =>
                {
                    let step = String::from_utf8_lossy(cmd)
                        .split_whitespace()
                        .last()
                        .unwrap()
                        .to_owned();
                    starts.lock().await.push(step);
                    (0, start_result.lock().await.take().unwrap(), "")
                }
                cmd if cmd.starts_with(b"sudo -k -S -p '' -- /usr/bin/python3 -I -B .mw-")
                    && cmd.ends_with(b"/vps.py cancel_https")
                    && sudo =>
                {
                    cancels.fetch_add(1, Ordering::SeqCst);
                    let mut off = super::install::examined();
                    off["tls_port"] = serde_json::json!(18443);
                    off["https"]["rollback"] = serde_json::json!("ok");
                    *diagnosis.lock().await = Some(serde_json::to_vec(&off).unwrap());
                    if close_only_channel.load(Ordering::SeqCst) {
                        handle.close(id).await.unwrap();
                        return;
                    }
                    handle
                        .disconnect(
                            russh::Disconnect::ByApplication,
                            "lost response".into(),
                            "en".into(),
                        )
                        .await
                        .unwrap();
                    return;
                }
                cmd if cmd.starts_with(b"cd .mw-")
                    && cmd.ends_with(b"-keyout server.key -outform DER")
                    && input.is_empty() =>
                {
                    (0, renewal.lock().await.csr.clone(), "")
                }
                cmd if cmd.starts_with(b"sudo -k -S -p '' -- /usr/bin/python3 -I -B .mw-")
                    && cmd.ends_with(b"/vps.py export_ca")
                    && sudo =>
                {
                    let mut renewal = renewal.lock().await;
                    renewal.steps.push("export_ca");
                    (0, serde_json::to_vec(&renewal.reply).unwrap(), "")
                }
                cmd if cmd.starts_with(b"sudo -k -S -p '' -- /usr/bin/python3 -I -B .mw-")
                    && cmd.ends_with(b"/vps.py publish")
                    && sudo =>
                {
                    let mut renewal = renewal.lock().await;
                    renewal.steps.push("publish");
                    let (_, folder) = std::str::from_utf8(cmd)
                        .unwrap()
                        .split_once(".mw-")
                        .unwrap();
                    let attempt = folder.strip_suffix("/vps.py publish").unwrap();
                    renewal.reply["https"]["publication_id"] = serde_json::json!(attempt);
                    *diagnosis.lock().await = Some(serde_json::to_vec(&renewal.reply).unwrap());
                    handle.close(id).await.unwrap();
                    return;
                }
                cmd if cmd.starts_with(b"sudo -k -S -p '' -- /usr/bin/python3 -I -B .mw-")
                    && cmd.ends_with(b"/vps.py diagnose")
                    && sudo =>
                {
                    renewal.lock().await.steps.push("diagnose");
                    (0, diagnosis.lock().await.take().unwrap_or_default(), "")
                }
                cmd if cmd.starts_with(b"sudo -k -S -p '' -- /usr/bin/python3 -I -B -c ")
                    && (cmd.ends_with(b" inspect") || cmd.ends_with(b" status"))
                    && input == b"example-sudo\n"
                    && !cmd.windows(12).any(|s| s == b"example-sudo") =>
                {
                    scripts.fetch_max(cmd.len(), Ordering::SeqCst);
                    if cmd.ends_with(b" status") && close_only_channel.load(Ordering::SeqCst) {
                        handle.close(id).await.unwrap();
                        return;
                    }
                    let busy = busy_once.swap(false, Ordering::SeqCst);
                    let current = if cmd.ends_with(b" inspect") {
                        staging_inspection.lock().await.take()
                    } else {
                        None
                    };
                    let result=current.or(start_status.lock().await.take()).unwrap_or_else(||
                        serde_json::to_vec(&serde_json::json!({"ok":true,"install_id":"","state":"empty","busy":busy,"public":false,"free_bytes":3000})).unwrap());
                    (0, result, "")
                }
                _ => (1, vec![], "permission denied"),
            };
            if !stdout.is_empty() {
                handle.data(id, stdout).await.unwrap();
            }
            if !stderr.is_empty() {
                handle.extended_data(id, 1, stderr).await.unwrap();
            }
            handle.exit_status_request(id, code).await.unwrap();
            handle.eof(id).await.unwrap();
            handle.close(id).await.unwrap();
        });
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        subsystem: &str,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        assert_eq!(subsystem, "sftp");
        self.subsystems.fetch_add(1, Ordering::SeqCst);
        if self.reject_sftp.load(Ordering::SeqCst) {
            session.channel_failure(id)?;
            session.close(id)?;
            return Ok(());
        }
        session.channel_success(id)?;
        let channel = self.channels.lock().await.remove(&id).unwrap();
        if let Some(tree) = self.tree.lock().await.clone() {
            tokio::spawn(russh_sftp::server::run(
                channel.into_stream(),
                tree.session(session.handle()),
            ));
            return Ok(());
        }
        tokio::spawn(russh_sftp::server::run(
            channel.into_stream(),
            self.sftp.clone(),
        ));
        Ok(())
    }
}

#[derive(Clone, Default)]
struct Files(Arc<Mutex<Vec<u8>>>);

impl Files {
    async fn metadata(&self, id: u32) -> Attrs {
        Attrs {
            id,
            attrs: FileAttributes {
                size: Some(self.0.lock().await.len() as u64),
                permissions: Some(0o100600),
                ..Default::default()
            },
        }
    }
}

fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    }
}

impl russh_sftp::server::Handler for Files {
    type Error = StatusCode;
    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }
    async fn mkdir(
        &mut self,
        id: u32,
        _: SftpString,
        attrs: FileAttributes,
    ) -> Result<Status, StatusCode> {
        assert_eq!(attrs.permissions, Some(0o700));
        Ok(ok(id))
    }
    async fn open(
        &mut self,
        id: u32,
        name: SftpString,
        flags: OpenFlags,
        attrs: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        if name.as_bytes().ends_with(b"/denied") {
            return Err(StatusCode::PermissionDenied);
        }
        if !flags.contains(OpenFlags::READ) {
            self.0.lock().await.clear();
            assert_eq!(attrs.permissions, Some(0o600));
            assert!(flags.contains(OpenFlags::CREATE | OpenFlags::WRITE | OpenFlags::EXCLUDE));
        }
        Ok(Handle {
            id,
            handle: name.into(),
        })
    }
    async fn write(
        &mut self,
        id: u32,
        _: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusCode> {
        let mut bytes = self.0.lock().await;
        assert_eq!(bytes.len() as u64, offset);
        bytes.extend(data);
        Ok(ok(id))
    }
    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
        Ok(ok(id))
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        let mut metadata = self.metadata(id).await;
        if path.as_bytes().ends_with(b"/symlink") {
            metadata.attrs.permissions = Some(0o120777);
        }
        Ok(metadata)
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, StatusCode> {
        let mut metadata = self.metadata(id).await;
        if handle.as_ref().ends_with(b"/resized") {
            metadata.attrs.size = Some(1024);
        }
        Ok(metadata)
    }

    async fn read(
        &mut self,
        id: u32,
        _: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusCode> {
        let bytes = self.0.lock().await;
        if offset >= bytes.len() as u64 {
            return Err(StatusCode::Eof);
        }
        Ok(Data {
            id,
            data: bytes[offset as usize..]
                .iter()
                .take(len as usize)
                .copied()
                .collect(),
        })
    }
}

fn key() -> PrivateKey {
    PrivateKey::random(&mut russh::keys::key::safe_rng(), Algorithm::Ed25519).unwrap()
}

async fn start(keys: Vec<PrivateKey>, key_only: bool) -> (SshTarget, Server) {
    start_with_limits(keys, key_only, russh::Limits::default()).await
}

async fn start_with_limits(
    keys: Vec<PrivateKey>,
    key_only: bool,
    limits: russh::Limits,
) -> (SshTarget, Server) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let target = SshTarget {
        ip: Ipv4Addr::LOCALHOST,
        port: listener.local_addr().unwrap().port(),
        login: "owner".into(),
    };
    let handler = Server::default();
    let server = handler.clone();
    tokio::spawn(async move {
        for key in keys {
            let (socket, _) = listener.accept().await.unwrap();
            let mut config = server::Config {
                keys: vec![key],
                limits: limits.clone(),
                auth_rejection_time: Duration::ZERO,
                ..Default::default()
            };
            if key_only {
                config.methods = russh::MethodSet::from(&[russh::MethodKind::PublicKey][..]);
            }
            let handler = server.clone();
            tokio::spawn(async move {
                if let Ok(session) = server::run_stream(Arc::new(config), socket, handler).await {
                    let _ = session.await;
                }
            });
        }
    });
    (target, handler)
}

fn server_info(id: &str) -> String {
    version_info(id, "0.2.2")
}

fn version_info(id: &str, version: &str) -> String {
    let body = serde_json::json!({"app":"mw","version":version,"api_version":mw_api::API_VERSION,"auth_required":true,
        "setup_required":false,"server_time":"2026-12-17T09:00:00","has_users":true,"vps_id":id}).to_string();
    format!("200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len())
}

async fn active_server() -> (Profile, Remote, Server) {
    let (target, server) = start(vec![key(); 3], false).await;
    let proof = ssh::probe_host(target).await.unwrap();
    let session = ssh::connect(&proof, &Credential::Password("valid-example".into()))
        .await
        .unwrap();
    let remote = Remote::new(Arc::new(session), Some("example-sudo".into()))
        .await
        .unwrap();
    let mut profile = Profile::new(proof, false, false).unwrap();
    profile.id = "aa".repeat(16);
    profile.phase = Phase::Active;
    profile.version = Some("0.2.2".into());
    profile.route = Some(Route::Ssh);
    (profile, remote, server)
}

async fn grants(server: &Server, profile: &Profile, times: usize) {
    let mut api = server.api.lock().await;
    for _ in 0..times {
        api.extend([server_info(&profile.id), "204 No Content\r\n\r\n".into()]);
    }
}

#[tokio::test]
async fn finished_command_removes_its_remote_folder() {
    let (p, r, server) = active_server().await;
    let tree = Tree::serve(&server).await;
    r.manage(&p.id, "restart").await.unwrap();
    assert_eq!(std::fs::read_dir(tree.home.path()).unwrap().count(), 0);
    server.close_only_channel.store(true, Ordering::SeqCst);
    assert_eq!(
        r.manage(&p.id, "restart").await.err().as_deref(),
        Some("retry")
    );
    assert_eq!(std::fs::read_dir(tree.home.path()).unwrap().count(), 1);
}

#[tokio::test]
async fn vps_refresh_cleans_the_previous_attempt() {
    use serde_json::json;
    for denied in [false, true] {
        let (mut p, r, server) = active_server().await;
        let tree = Tree::serve(&server).await;
        tree.fail_cleanup.store(denied, Ordering::SeqCst);
        p.transfer = true;
        p.phase = Phase::Staging;
        let old = p.attempt.clone();
        let previous = "bc".repeat(16);
        p.reset_attempt = Some(previous.clone());
        for attempt in [&old, &previous] {
            r.stage(attempt, &json!({"install_id":p.id,"operation_id":attempt}))
                .await
                .unwrap();
        }
        p.renumber(&r, Some(old.clone())).await.unwrap();
        assert_ne!(p.attempt, old);
        assert!(p.phase == Phase::Preparing);
        assert_eq!(p.reset_attempt.as_ref(), Some(&old));
        let calls = tree.commands.lock().await;
        assert_eq!(calls.len(), 2);
        for id in [old, previous] {
            assert_eq!(tree.home.path().join(format!(".mw-{id}")).exists(), denied);
            assert!(calls.contains(&(id, "cleanup".into())));
        }
    }
}

#[tokio::test]
async fn discard_leaves_unknown_subdirectories_intact() {
    use std::fs;
    let (p, r, server) = active_server().await;
    let tree = Tree::serve(&server).await;
    r.stage(&p.attempt, &serde_json::json!({})).await.unwrap();
    let folder = tree.home.path().join(format!(".mw-{}", p.attempt));
    fs::create_dir(folder.join("other")).unwrap();
    fs::write(folder.join("other/data"), b"keep").unwrap();
    r.discard(&p.attempt, false).await;
    assert_eq!(fs::read(folder.join("other/data")).unwrap(), b"keep");
    assert!(folder.join("vps.py").exists());
}

#[tokio::test]
async fn vps_backup_download_cleans_up_after_a_lost_connection() {
    use keyring::{Entry, mock::MockCredential};
    let (mut p, r, server) = active_server().await;
    p.remembered = true;
    let tree = Tree::serve(&server).await;
    tree.disconnect_read.store(true, Ordering::SeqCst);
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    p.save(data).unwrap();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    net.route_vps(p.private_peer(&r), false).await.unwrap();
    grants(&server, &p, 1).await;
    let state = Controller::default();
    *locked(&state.active) = Some(r);
    let dest = data.join("copy.tar");
    let entry = Arc::new(Entry::new_with_credential(Box::new(
        MockCredential::default(),
    )));
    let account = secrets::account(&p.id, &p.proof);
    let result = secrets::TEST_ENTRY
        .scope((account, entry), async {
            secrets::save(
                &p.id,
                &p.proof,
                &Credential::Password("valid-example".into()),
                Some("example-sudo"),
            )
            .await
            .unwrap();
            state.fetch_backup(&net, Some("sample"), &p, &dest).await
        })
        .await;
    assert_eq!(result, Err("backup_failed".into()));
    assert!(!dest.exists());
    let calls = tree.commands.lock().await;
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].1, "export_backup");
    assert_eq!(calls[1], (calls[0].0.clone(), "cleanup".into()));
    assert_eq!(server.passwords.load(Ordering::SeqCst), 2);
    assert_eq!(std::fs::read_dir(tree.home.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn failed_upgrade_removes_uploaded_image() {
    use serde_json::json;
    let (p, r, server) = active_server().await;
    let tree = Tree::serve(&server).await;
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    p.save(data).unwrap();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    net.route_vps(p.private_peer(&r), false).await.unwrap();
    grants(&server, &p, 1).await;
    let state = Controller::default();
    let bundle =
        serde_json::from_value(json!({"format":1,"api":1,"platform":"linux","tag":"0.2.6",
        "name":"image.tar.gz","size":5,"sha256":"aa".repeat(32),"postgres":"example"}))
        .unwrap();
    let image = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(image.path(), b"image").unwrap();
    let result = state
        .apply_upgrade(&net, Some("sample"), &p, &r, (bundle, image))
        .await;
    assert_eq!(result.err().as_deref(), Some("bundle_invalid"));
    let calls = tree.commands.lock().await;
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].1, "upgrade");
    assert_eq!(calls[1], (calls[0].0.clone(), "cleanup".into()));
    assert_eq!(std::fs::read_dir(tree.home.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn tunnel_keeps_live_session_after_refused_channel() {
    use super::super::transport::Tunnel;
    use keyring::{Entry, mock::MockCredential};
    let (p, r, server) = active_server().await;
    let tunnel = Tunnel::with_session(p.proof.clone(), p.api_port, r.session.clone());
    server.refuse_channel.store(true, Ordering::SeqCst);
    let account = secrets::account(&p.id, &p.proof);
    let entry = Arc::new(Entry::new_with_credential(Box::new(
        MockCredential::default(),
    )));
    secrets::TEST_ENTRY
        .scope((account, entry), async {
            assert!(tunnel.open(&p.id).await.is_err());
            let mut channel = tunnel.open(&p.id).await.unwrap();
            channel.write_all(b"ping").await.unwrap();
            let mut echo = [0; 4];
            channel.read_exact(&mut echo).await.unwrap();
            assert_eq!(&echo, b"ping");
            assert!(r.session.exec("disconnect-test", &[]).await.is_err());
            assert!(tunnel.open(&p.id).await.is_err());
            assert_eq!(server.passwords.load(Ordering::SeqCst), 1);
        })
        .await;
}

#[tokio::test]
async fn concurrent_tunnel_requests_share_one_failed_connection() {
    use super::super::transport::Tunnel;
    use keyring::{Entry, mock::MockCredential};
    let endpoint = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let proof = ssh::HostProof {
        target: SshTarget {
            ip: Ipv4Addr::LOCALHOST,
            port: endpoint.local_addr().unwrap().port(),
            login: "owner".into(),
        },
        fingerprint: "unused".into(),
    };
    let id = "ab".repeat(16);
    let account = secrets::account(&id, &proof);
    let entry = Arc::new(Entry::new_with_credential(Box::new(
        MockCredential::default(),
    )));
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = accepted.clone();
    let server = tokio::spawn(async move {
        while let Ok((socket, _)) = endpoint.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            drop(socket);
        }
    });
    secrets::TEST_ENTRY
        .scope((account, entry), async {
            secrets::save(&id, &proof, &Credential::Password("example".into()), None)
                .await
                .unwrap();
            let tunnel = Tunnel::new(proof, 8080);
            let (a, b, c) = tokio::join!(tunnel.open(&id), tunnel.open(&id), tunnel.open(&id));
            assert!(a.is_err() && b.is_err() && c.is_err());
            assert_eq!(accepted.load(Ordering::SeqCst), 1);
            assert!(tunnel.open(&id).await.is_err());
            assert_eq!(accepted.load(Ordering::SeqCst), 2);
        })
        .await;
    server.abort();
}

fn transfer_report(files: u64, bytes: u64) -> mw_core::TransferReport {
    mw_core::TransferReport {
        orders: 0,
        clients: 0,
        attachments: 0,
        rows: 0,
        files,
        bytes,
    }
}

#[tokio::test]
async fn workshop_tree_round_trips_over_sftp() {
    use std::fs;
    let (p, r, server) = active_server().await;
    let tree = Tree::serve(&server).await;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    let dest = temp.path().join("returned");
    fs::create_dir_all(source.join("attachments/one/two")).unwrap();
    let large = vec![42; 1024 * 1024 + 64];
    let entries = [
        ("mywork.db", b"database".as_slice()),
        ("mywork-transfer.json", b"{}"),
        ("attachments/one/two/пустой", b""),
        ("attachments/file", &large),
        ("attachments/one/two/file", &large),
    ];
    for (name, bytes) in entries {
        fs::write(source.join(name), bytes).unwrap();
    }
    r.stage(&p.attempt, &serde_json::json!({})).await.unwrap();
    let warm = r.warm(&p.attempt, &source, |_| Ok(())).await.unwrap();
    assert_eq!(warm.len(), 1);
    r.send_tree(&p.attempt, &source, warm, |_| Ok(()))
        .await
        .unwrap();
    assert_eq!(tree.renames.load(Ordering::SeqCst), 1);
    let remote = format!(".mw-{}/transfer", p.attempt);
    r.session
        .download_workshop(&remote, &dest, &transfer_report(3, 2 * large.len() as u64))
        .await
        .unwrap();
    for (name, bytes) in entries {
        assert!(fs::read(dest.join(name)).unwrap() == bytes, "{name}");
    }
}

#[tokio::test]
async fn download_workshop_rejects_unexpected_trees() {
    use std::fs;
    let (_, r, server) = active_server().await;
    let tree = Tree::serve(&server).await;
    let temp = tempfile::tempdir().unwrap();
    for case in [
        "extra",
        "missing",
        #[cfg(unix)]
        "link",
        #[cfg(unix)]
        "invalid_name",
    ] {
        let source = tree.home.path().join(case);
        let files = source.join("attachments");
        fs::create_dir_all(&files).unwrap();
        fs::write(source.join("mywork.db"), b"db").unwrap();
        fs::write(source.join("mywork-transfer.json"), b"{}").unwrap();
        match case {
            "extra" => {
                fs::write(files.join("file"), b"db").unwrap();
                fs::write(source.join("extra"), b"data").unwrap();
            }
            "missing" => {}
            #[cfg(unix)]
            "link" => {
                std::os::unix::fs::symlink(source.join("mywork.db"), files.join("link")).unwrap()
            }
            #[cfg(unix)]
            "invalid_name" => fs::write(files.join("a\\b"), b"db").unwrap(),
            _ => unreachable!(),
        }
        assert!(
            r.session
                .download_workshop(case, &temp.path().join(case), &transfer_report(1, 2))
                .await
                .is_err(),
            "{case}"
        );
    }
}

#[tokio::test]
async fn transfer_tree_reuses_sftp_sessions() {
    use std::fs;
    let (p, r, server) = active_server().await;
    let tree = Tree::serve(&server).await;
    let temp = tempfile::tempdir().unwrap();
    for folder in ["one", "two"] {
        let path = temp.path().join(folder);
        fs::create_dir(&path).unwrap();
        for n in 0..25 {
            fs::write(path.join(n.to_string()), b"abc").unwrap();
        }
    }
    r.stage(&p.attempt, &serde_json::json!({})).await.unwrap();
    let stage = server.subsystems.swap(0, Ordering::SeqCst);
    r.send_tree(&p.attempt, temp.path(), Default::default(), |_| Ok(()))
        .await
        .unwrap();
    let count = server.subsystems.load(Ordering::SeqCst);
    assert!(count <= 2, "send_tree · {count}");
    assert!(stage <= 2, "stage · {stage}");
    assert_eq!(
        fs::read(
            tree.home
                .path()
                .join(format!(".mw-{}/transfer/two/24", p.attempt))
        )
        .unwrap(),
        b"abc"
    );
}

#[tokio::test]
async fn vps_backup_download_keeps_verified_copy_after_remote_cleanup() {
    let (p, r, server) = active_server().await;
    let tree = Tree::serve(&server).await;
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    p.save(data).unwrap();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    net.route_vps(p.private_peer(&r), false).await.unwrap();
    grants(&server, &p, 2).await;
    let state = Controller::default();
    *locked(&state.active) = Some(r);
    let dest = data.join("copy.tar");
    assert_eq!(
        state.fetch_backup(&net, Some("sample"), &p, &dest).await,
        Ok(true)
    );
    assert_eq!(std::fs::read(dest).unwrap(), b"example");
    assert_eq!(std::fs::read_dir(tree.home.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn vps_maintain_skips_fresh_and_releases_after_denial() {
    use super::super::{PROFILE, Workstation, vps_maintain};
    use crate::support::{maintenance, maintenance_profile};
    use mw_core::Clock;
    use tauri::Manager;

    let (mut p, remote, server) = active_server().await;
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let app = workstation(data).await;
    let net = app.state::<Arc<Network>>();
    let state = app.state::<Arc<Controller>>();
    net.route_vps(p.private_peer(&remote), false).await.unwrap();
    // Сеанс доступен, поэтому попытку продления до проверки прав увидит сервер.
    *locked(&state.active) = Some(remote);
    let maintain = || vps_maintain(app.state(), app.state(), "sample".into());
    server.api.lock().await.extend([
        server_info(&p.id),
        "403 Forbidden\r\nContent-Length: 0\r\n\r\n".into(),
    ]);

    // У владельца только SSH. Без сертификата проверять права на продление незачем.
    p.save(data).unwrap();
    assert_eq!(maintain().await, Ok(false));
    assert_eq!(server.api.lock().await.len(), 2);

    let now = mw_core::SystemClock.now_utc().timestamp();
    p.root = Some(b"root".to_vec());
    p.published = true;
    p.workstation = Workstation::Ok;
    p.expires = Some(now + 31 * 86400);
    p.save(data).unwrap();
    assert_eq!(maintain().await, Ok(false));
    assert_eq!(server.api.lock().await.len(), 2);

    p.expires = Some(now + 30 * 86400);
    assert!(!p.renewal_due(now - 1));
    assert!(p.renewal_due(now));
    p.save(data).unwrap();
    let before = std::fs::read(data.join(PROFILE)).unwrap();
    let mode = net.change_mode().unwrap();
    assert_eq!(maintain().await, Err("busy".into()));
    drop(mode);
    assert!(state.task.try_lock().is_ok());
    assert_eq!(server.api.lock().await.len(), 2);

    maintenance(async {
        assert_eq!(maintain().await, Err("denied".into()));
        assert_eq!(maintenance_profile().as_deref(), Some(""));
    })
    .await;
    assert_eq!(maintenance_profile(), None);
    assert!(server.api.lock().await.is_empty());
    assert_eq!(server.scripts.load(Ordering::SeqCst), 0);
    assert!(server.renewal.lock().await.steps.is_empty());
    assert_eq!(std::fs::read(data.join(PROFILE)).unwrap(), before);
    assert!(state.task.try_lock().is_ok());
    assert!(net.change_mode().is_ok());
}

#[tokio::test]
async fn vps_background_renewal_without_ssh_keeps_the_confirmed_invitation() {
    use super::super::{Workstation, vps_maintain};
    use mw_core::Clock;
    use tauri::Manager;
    for (days, wrong_server) in [(20, false), (8, false), (7, false), (5, false), (20, true)] {
        let (mut p, r, server) = active_server().await;
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let net = Network::start(data, data, None, crate::network::Settings::default()).await;
        net.route_vps(p.private_peer(&r), false).await.unwrap();
        p.root = Some(b"root".to_vec());
        p.published = true;
        p.workstation = Workstation::Ok;
        p.expires = Some(mw_core::SystemClock.now_utc().timestamp() + days * 86400);
        p.save(data).unwrap();
        let state = Arc::new(Controller::default());
        if wrong_server {
            *locked(&state.active) = Some(r);
            let mut other = super::install::pending();
            other["install_id"] = serde_json::json!("bb".repeat(16));
            *server.start_status.lock().await = Some(serde_json::to_vec(&other).unwrap());
        }
        let app = tauri::test::mock_app();
        app.manage(net);
        app.manage(state);
        grants(&server, &p, 1).await;
        let warn = vps_maintain(app.state(), app.state(), "sample".into())
            .await
            .unwrap();
        let saved = Profile::read(data).unwrap().unwrap();
        assert_eq!(warn, days <= 7);
        assert!(saved.support_id.is_some());
        assert_eq!(
            saved.problem.as_deref(),
            Some(if wrong_server {
                "wrong_server"
            } else {
                "needs_connection"
            })
        );
        assert_eq!(saved.published, !wrong_server);
        assert_eq!(saved.workstation == Workstation::Ok, !wrong_server);
    }
}

#[tokio::test]
async fn vps_cancel_drops_the_draft_without_a_connection() {
    use super::super::{Draft, session_key, vps_cancel};
    use tauri::Manager;
    let (p, r, server) = active_server().await;
    let data = tempfile::tempdir().unwrap();
    let net = Network::start(
        data.path(),
        data.path(),
        None,
        crate::network::Settings::default(),
    )
    .await;
    net.route_vps(p.private_peer(&r), false).await.unwrap();
    let state = Arc::new(Controller::default());
    *state.draft.lock().await = Some(Draft {
        profile: p.clone(),
        replaced: None,
        pending_login: None,
        session: session_key(Some("sample")),
        key: None,
        connection: None,
        review_id: None,
        existing: true,
    });
    let app = tauri::test::mock_app();
    app.manage(net);
    app.manage(state.clone());
    server.refuse_channel.store(true, Ordering::SeqCst);
    assert_eq!(
        vps_cancel(app.state(), app.state(), Some("other".into()), p.id.clone())
            .await
            .err()
            .as_deref(),
        Some("denied")
    );
    assert!(state.draft.lock().await.is_some());
    assert!(matches!(
        vps_cancel(app.state(), app.state(), Some("sample".into()), p.id).await,
        Ok(None)
    ));
    assert!(state.draft.lock().await.is_none());
    assert!(server.refuse_channel.load(Ordering::SeqCst));
}

#[tokio::test]
async fn vps_background_install_retry_has_its_own_durable_attempt() {
    let (mut p, remote, server) = active_server().await;
    p.phase = Phase::Pending;
    p.support_id = Some("ab".repeat(16));
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    let state = Arc::new(Controller::default());
    *locked(&state.active) = Some(remote);
    server.busy_once.store(true, Ordering::SeqCst);
    let guard = state.task.clone().try_lock_owned().unwrap();
    let initial = state.begin(net, p.clone(), None, None, guard).unwrap();
    let _completed = tokio::time::timeout(Duration::from_secs(20), state.task.lock())
        .await
        .unwrap();
    let status = locked(&state.progress).as_ref().unwrap().1.clone();
    assert_eq!(initial.previous_support_id, p.support_id);
    assert_ne!(initial.support_id, p.support_id);
    assert_eq!(status.stage, "paused");
    assert_eq!(status.problem.as_deref(), Some("outdated"));
    assert_eq!(status.previous_support_id, initial.support_id);
    assert_ne!(status.support_id, initial.support_id);
    let saved = Profile::read(data).unwrap().unwrap();
    assert_eq!(saved.support_id, status.support_id);
    assert_eq!(saved.previous_support_id, initial.support_id);
    assert_eq!(saved.attempt, p.attempt);
}

#[tokio::test]
async fn vps_status_job_preserves_outer_maintenance_scope() {
    use super::super::vps_status;
    use crate::support::{maintenance, maintenance_profile};
    use tauri::Manager;

    let (mut p, remote, server) = active_server().await;
    let temp = tempfile::tempdir().unwrap();
    let app = workstation(temp.path()).await;
    let net = app.state::<Arc<Network>>();
    let state = app.state::<Arc<Controller>>();
    net.route_vps(p.private_peer(&remote), false).await.unwrap();
    p.ssh_checked = true;
    p.accept_diagnosis(serde_json::from_value(super::install::examined()).unwrap())
        .unwrap();
    p.save(temp.path()).unwrap();
    *locked(&state.active) = Some(remote);

    let grant = |scope: &str| {
        let header = format!("x-mw-support-scope: {scope}\r\n");
        let info = version_info(&p.id, "0.2.8");
        [
            info.replace("200 OK\r\n", &format!("200 OK\r\n{header}")),
            format!("204 No Content\r\n{header}\r\n"),
        ]
    };
    let scope = "ab".repeat(16);
    let owner = Some("sample");
    server.api.lock().await.extend(grant(&scope));
    let offered = maintenance(async {
        let checked = state.status_job(&net, owner, &p.id).await.unwrap();
        assert_eq!(checked.id, p.id);
        assert_eq!(maintenance_profile(), Some(format!("vps-{}-{scope}", p.id)));
        state.offer(owner, &p).unwrap()
    })
    .await;
    assert!(offered.review_id.is_some());
    assert!(offered.actions.contains(&"publish"));
    assert_eq!(maintenance_profile(), None);
    assert!(server.api.lock().await.is_empty());

    // Самостоятельный опрос должен заново установить контекст до сверки доступных действий.
    let status = || vps_status(app.state(), app.state(), Some("sample".into()));
    server.api.lock().await.extend(grant(&scope));
    let same = status().await.unwrap().unwrap();
    assert_eq!(same.review_id, offered.review_id);
    assert!(same.actions.contains(&"publish"));
    assert!(server.api.lock().await.is_empty());
    assert_eq!(maintenance_profile(), None);

    server.api.lock().await.extend(grant(&"ba".repeat(16)));
    let changed = status().await.unwrap().unwrap();
    assert!(changed.review_id.is_none());
    assert!(!changed.actions.contains(&"publish"));
    assert!(locked(&state.review).is_none());
    assert!(server.api.lock().await.is_empty());
    assert_eq!(maintenance_profile(), None);
}

#[tokio::test]
async fn vps_denied_diagnosis_and_database_change_retire_previous_actions() {
    use tauri::Manager;
    let (mut p, remote, server) = active_server().await;
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    net.route_vps(p.private_peer(&remote), false).await.unwrap();
    p.ssh_checked = true;
    p.accept_diagnosis(serde_json::from_value(super::install::examined()).unwrap())
        .unwrap();
    p.save(data).unwrap();
    let state = Arc::new(Controller::default());
    *locked(&state.active) = Some(remote);
    let app = tauri::test::mock_app();
    app.manage(net.clone());
    app.manage(state.clone());
    let owner = Some("sample");
    for denied in [true, false] {
        let status = crate::support::maintenance(async {
            crate::support::authorize_maintenance(Some(format!("vps-legacy-{}", p.id))).unwrap();
            state.offer(owner, &p).unwrap()
        })
        .await;
        assert!(status.actions.contains(&"publish"));
        if denied {
            server.api.lock().await.extend([
                server_info(&p.id),
                "403 Forbidden\r\nContent-Length: 0\r\n\r\n".into(),
            ]);
            let selection = serde_json::from_str(r#"{"kind":"diagnose"}"#).unwrap();
            let result = state.access_https(&net, owner, &p.id, selection).await;
            assert_eq!(result.err().as_deref(), Some("denied"));
            grants(&server, &p, 1).await;
        } else {
            let header = format!("x-mw-support-scope: {}\r\n", "ba".repeat(16));
            let info = server_info(&p.id)
                .replace("0.2.2", "0.2.3")
                .replace("200 OK\r\n", &format!("200 OK\r\n{header}"));
            server
                .api
                .lock()
                .await
                .extend([info, format!("204 No Content\r\n{header}\r\n")]);
        }
        let status = super::super::vps_status(app.state(), app.state(), Some("sample".into()))
            .await
            .unwrap()
            .unwrap();
        assert!(
            status.review_id.is_none() && !status.actions.contains(&"publish"),
            "denied={denied}"
        );
        assert!(locked(&state.review).is_none());
    }
}

#[tokio::test]
async fn vps_open_ssh_after_restart_uses_a_separate_profile_and_same_workshop() {
    use super::super::{Action, Selection, reconnect::Request, vps_status};
    use crate::{launch, network::Settings};
    use keyring::{Entry, mock::MockCredential};
    use tauri::Manager;
    for (remembered, denied) in [(false, false), (true, false), (false, true)] {
        let (mut p, remote, server) = active_server().await;
        p.route = Some(Route::Https);
        p.root = Some(b"root".to_vec());
        p.remembered = remembered;
        p.ssh_checked = true;
        let home = tempfile::tempdir().unwrap();
        let data = home.path();
        p.save(data).unwrap();
        let net = Network::start(data, data, None, Settings::default()).await;
        net.route_vps(p.public_peer().unwrap(), false)
            .await
            .unwrap();
        let running = launch::start(data, data).await.unwrap();
        let old_profile = running.profile;
        let old_url = running.url.clone();
        let state = Arc::new(Controller::default());
        let app = tauri::test::mock_app();
        app.manage(running.network.clone());
        app.manage(state.clone());
        *locked(&state.active) = Some(remote);
        let token = Some("sample");
        let status = crate::support::maintenance(async {
            crate::support::authorize_maintenance(Some(format!("vps-legacy-{}", p.id))).unwrap();
            state.offer(token, &p).unwrap()
        })
        .await;
        grants(&server, &p, 2).await;
        let refused = || {
            [
                server_info(&p.id),
                "403 Forbidden\r\nContent-Length: 0\r\n\r\n".into(),
            ]
        };
        if denied {
            // Отказ в праве после записи маршрута, до выдачи ответа владельцу.
            server.api.lock().await.extend(refused());
        } else {
            grants(&server, &p, 1).await;
        }
        let action = Selection {
            kind: Action::OpenSsh,
            review_id: status.review_id,
            endpoint: None,
        };
        let result = state
            .access_https(&running.network, token, &p.id, action)
            .await;
        if denied {
            assert_eq!(result.err().as_deref(), Some("denied"));
        } else {
            let result = result.unwrap();
            assert_eq!(result.route, Some(Route::Ssh));
            assert!(result.ssh_checked);
            assert_eq!(
                serde_json::to_value(result).unwrap()["ssh_restart_required"],
                true
            );
        }
        assert_ne!(
            old_profile,
            Some(running.network.vps_peer().await.unwrap().profile())
        );
        // Даже с кэшем доступ проверяется заново. Отказ не позволяет узнать статус.
        let status = |session: &str| vps_status(app.state(), app.state(), Some(session.into()));
        server.api.lock().await.extend(refused());
        assert_eq!(status("sample").await.err().as_deref(), Some("denied"));
        grants(&server, &p, 2).await;
        for session in ["sample", "sample-next"] {
            let view = status(session).await.unwrap().unwrap();
            assert_eq!(view.route, Some(Route::Ssh));
            assert!(!view.actions.contains(&"open_ssh"));
            assert_eq!(
                serde_json::to_value(view).unwrap()["ssh_restart_required"],
                true
            );
        }
        *server.diagnosis.lock().await =
            Some(serde_json::to_vec(&super::install::examined()).unwrap());
        grants(&server, &p, 3).await;
        let diagnose = serde_json::from_str(r#"{"kind":"diagnose"}"#).unwrap();
        let checked = state
            .access_https(&running.network, Some("sample-next"), &p.id, diagnose)
            .await
            .unwrap();
        assert!(checked.ssh_checked);
        assert_eq!(
            serde_json::to_value(checked).unwrap()["ssh_restart_required"],
            true
        );
        running.shutdown().await.unwrap();

        let next = launch::start(data, data).await.unwrap();
        assert_ne!(old_profile, next.profile);
        assert_ne!(old_url, next.url);
        let peer = next.network.vps_peer().await.unwrap();
        assert!(super::super::owner(data, &peer));
        let saved = Arc::new(Entry::new_with_credential(Box::new(
            MockCredential::default(),
        )));
        if remembered {
            let encoded = secrets::encode(&Credential::Password("valid-example".into()), None)
                .await
                .unwrap();
            secrets::write(&saved, &encoded).unwrap();
        }
        server
            .api
            .lock()
            .await
            .extend([server_info(&p.id), server_info(&p.id)]);
        let verified = secrets::TEST_ENTRY
            .scope(
                (secrets::account(&p.id, &p.proof), saved),
                peer.verify_vps(),
            )
            .await;
        if remembered {
            verified.unwrap();
        } else {
            assert!(verified.is_err());
            let session = ssh::connect(&p.proof, &Credential::Password("valid-example".into()))
                .await
                .unwrap();
            let restore = Request {
                start: false,
                fresh: true,
                sudo: zeroize::Zeroizing::new(None),
            };
            assert!(
                !restore
                    .restore(&next.network, &peer, &p, Arc::new(session))
                    .await
                    .unwrap()
            );
        }
        // У окна, открытого после перезапуска, запрос проходит через туннель.
        let mut client = tokio::net::TcpStream::connect(
            next.url.trim_start_matches("http://").trim_end_matches('/'),
        )
        .await
        .unwrap();
        client
            .write_all(
                b"GET /api/v1/server-info HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        let mut response = String::new();
        tokio::time::timeout(Duration::from_secs(5), client.read_to_string(&mut response))
            .await
            .unwrap()
            .unwrap();
        assert!(
            response.starts_with("HTTP/1.1 200") && response.contains(&p.id),
            "{response}"
        );
        assert!(server.api.lock().await.is_empty());
        let reopened = tauri::test::mock_app();
        reopened.manage(next.network.clone());
        reopened.manage(Arc::new(Controller::default()));
        grants(&server, &p, 1).await;
        let view = vps_status(
            reopened.state(),
            reopened.state(),
            Some("sample-reopened".into()),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(view.route, Some(Route::Ssh));
        assert_eq!(
            serde_json::to_value(view).unwrap()["ssh_restart_required"],
            false
        );
        next.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn vps_expired_reconnect_only_starts_private_api_after_explicit_fresh_ssh() {
    use super::super::{Transport, reconnect::Request};
    use zeroize::Zeroizing;
    for route in [Route::Ssh, Route::Https] {
        let (mut p, remote, server) = active_server().await;
        p.route = Some(route);
        p.root = Some(b"root".to_vec());
        p.published = true;
        p.expires = Some(1);
        let data = tempfile::tempdir().unwrap();
        p.save(data.path()).unwrap();
        let net = Network::start(
            data.path(),
            data.path(),
            None,
            crate::network::Settings::default(),
        )
        .await;
        let peer = if route == Route::Ssh {
            p.private_peer(&remote)
        } else {
            p.public_peer().unwrap()
        };
        net.route_vps(peer.clone(), false).await.unwrap();
        let unavailable = "503 Service Unavailable\r\nContent-Length: 0\r\n\r\n";
        server.api.lock().await.extend([
            unavailable.into(),
            unavailable.into(),
            unavailable.into(),
            server_info(&p.id),
        ]);
        for (start, fresh) in [(false, true), (true, false)] {
            let request = Request {
                start,
                fresh,
                sudo: Zeroizing::new(None),
            };
            assert_eq!(
                request
                    .restore(&net, &peer, &p, remote.session.clone())
                    .await,
                Err("start_required".into())
            );
            assert!(server.starts.lock().await.is_empty());
            assert_eq!(server.scripts.load(Ordering::SeqCst), 0);
            assert!(server.sftp.0.lock().await.is_empty());
        }
        let fresh = ssh::connect(&p.proof, &Credential::Password("valid-example".into()))
            .await
            .unwrap();
        let mut response = super::install::examined();
        response["step"] = serde_json::json!("ready");
        response["public"] = serde_json::json!(true);
        *server.start_status.lock().await = Some(serde_json::to_vec(&response).unwrap());
        *server.start_result.lock().await = Some(serde_json::to_vec(&response).unwrap());
        let request = Request {
            start: true,
            fresh: true,
            sudo: Zeroizing::new(Some("example-sudo".into())),
        };
        assert_eq!(
            request.restore(&net, &peer, &p, Arc::new(fresh)).await,
            Ok(route == Route::Https)
        );
        assert_eq!(&*server.starts.lock().await, &["start_private"]);
        assert_eq!(server.passwords.load(Ordering::SeqCst), 2);
        assert!(server.api.lock().await.is_empty());
        assert!(matches!(
            net.vps_peer().await.unwrap().vps,
            Some(Transport::Private { .. })
        ));
        let restored = Profile::read(data.path()).unwrap().unwrap();
        assert_eq!(restored.proof, p.proof);
        assert_eq!(restored.root, p.root);
        assert_eq!(restored.route, Some(Route::Ssh));
        assert!(!restored.published);
        assert!(restored.renewal_due(2));
    }
}

#[tokio::test]
async fn vps_expired_start_refuses_another_installation_occupied_port_and_changed_api() {
    use super::super::reconnect::Request;
    use zeroize::Zeroizing;
    for failure in ["status", "port", "api"] {
        let (mut p, remote, server) = active_server().await;
        p.route = Some(Route::Https);
        p.root = Some(b"root".to_vec());
        p.expires = Some(1);
        let data = tempfile::tempdir().unwrap();
        p.save(data.path()).unwrap();
        let net = Network::start(
            data.path(),
            data.path(),
            None,
            crate::network::Settings::default(),
        )
        .await;
        let peer = p.public_peer().unwrap();
        net.route_vps(peer.clone(), false).await.unwrap();
        let other = "ef".repeat(16);
        server.api.lock().await.extend([
            "503 Service Unavailable\r\nContent-Length: 0\r\n\r\n".into(),
            server_info(&other),
        ]);
        let mut response = super::install::examined();
        response["step"] = serde_json::json!("ready");
        if failure == "status" {
            response["install_id"] = serde_json::json!(other);
        }
        *server.start_status.lock().await = Some(serde_json::to_vec(&response).unwrap());
        if failure == "port" {
            response["ok"] = serde_json::json!(false);
            response["error"] = serde_json::json!("port");
            response["issue"] = serde_json::json!({"stage":"port","code":"occupied","resource":"http","expected":"8080","source":"server","checked_at":1});
        }
        *server.start_result.lock().await = Some(serde_json::to_vec(&response).unwrap());
        let request = Request {
            start: true,
            fresh: true,
            sudo: Zeroizing::new(Some("example-sudo".into())),
        };
        let code = if failure == "port" {
            "occupied"
        } else {
            "wrong_server"
        };
        assert_eq!(
            request.restore(&net, &peer, &p, remote.session).await,
            Err(code.into()),
            "{failure}"
        );
        assert_eq!(
            server.starts.lock().await.len(),
            usize::from(failure != "status")
        );
        assert_eq!(net.vps_peer().await.unwrap().profile(), peer.profile());
        assert_eq!(Profile::read(data.path()).unwrap().unwrap().root, p.root);
    }
}

#[tokio::test]
async fn vps_active_setup_can_connect_but_cannot_manage_the_new_workshop() {
    use tauri::Manager;
    for (_, db) in mw_db::testing::all_backends().await {
        let (p, remote, server) = active_server().await;
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let net = Network::start(data, data, Some(core), crate::network::Settings::default()).await;
        let state = Arc::new(Controller::default());
        *locked(&state.hold) = Some(net.reserve_vps(None, false).await.unwrap());
        net.route_vps(p.private_peer(&remote), false).await.unwrap();
        p.save(data).unwrap();
        *locked(&state.active) = Some(remote);
        state.set(None, &p, "ready");
        let app = tauri::test::mock_app();
        app.manage(net.clone());
        app.manage(state.clone());
        server.api.lock().await.push_back(server_info(&p.id));
        *server.diagnosis.lock().await =
            Some(serde_json::to_vec(&super::install::examined()).unwrap());
        let selection = serde_json::from_str(r#"{"kind":"diagnose"}"#).unwrap();
        let result = state.access_https(&net, None, &p.id, selection).await;
        assert_eq!(result.err().as_deref(), Some("denied"));
        assert_eq!(
            state.job(&net, None, &p.id).await.err().as_deref(),
            Some("denied")
        );
        assert!(server.diagnosis.lock().await.is_some());
        let status = super::super::vps_status(app.state(), app.state(), None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(status.stage, "ready");
        assert_eq!(status.route, Some(Route::Ssh));
        assert!(status.review_id.is_none() && status.actions.is_empty());
        assert_eq!(
            serde_json::to_value(status).unwrap()["ssh_restart_required"],
            false
        );
        net.vps_peer().await.unwrap().verify_vps().await.unwrap();
    }
}

#[tokio::test]
async fn vps_expired_public_owner_before_login_only_recovers_the_private_route() {
    use super::super::{Transport, maintenance::resume_with};
    let (mut p, remote, server) = active_server().await;
    p.route = Some(Route::Https);
    p.published = true;
    p.remembered = true;
    p.root = Some(b"root".to_vec());
    p.expires = Some(1);
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    net.route_vps(p.public_peer().unwrap(), false)
        .await
        .unwrap();
    p.save(data).unwrap();
    server
        .api
        .lock()
        .await
        .push_back(server_info(&"de".repeat(16)));
    assert!(resume_with(&net, Some(remote.clone())).await.is_err());
    assert!(matches!(
        net.vps_peer().await.unwrap().vps,
        Some(Transport::Public { .. })
    ));
    server.api.lock().await.push_back(server_info(&p.id));
    resume_with(&net, Some(remote.clone())).await.unwrap();
    assert!(matches!(
        net.vps_peer().await.unwrap().vps,
        Some(Transport::Private { .. })
    ));
    assert_eq!(server.scripts.load(Ordering::SeqCst), 0);
    assert!(server.sftp.0.lock().await.is_empty());
    let saved = Profile::read(data).unwrap().unwrap();
    assert_eq!(saved.route, Some(Route::Ssh));
    assert_eq!(saved.root, p.root);
    assert!(!saved.published);
    assert!(saved.renewal_due(2));
    grants(&server, &saved, 3).await;
    let mut response = super::install::pending();
    response["https"]["status"] = serde_json::json!("confirmed");
    response["https"]["local"] = serde_json::json!("failed");
    response["https"]["ip"] = serde_json::json!("127.0.0.1");
    response["https"]["issue"] = serde_json::json!({"stage":"certificate","code":"expired","resource":"https","source":"server","checked_at":1});
    *server.diagnosis.lock().await = Some(serde_json::to_vec(&response).unwrap());
    let state = Controller::default();
    *locked(&state.active) = Some(remote);
    let selection = serde_json::from_str(r#"{"kind":"diagnose"}"#).unwrap();
    let status = state
        .access_https(&net, Some("sample"), &p.id, selection)
        .await
        .unwrap();
    assert!(status.actions.contains(&"renew"));
    assert!(!status.actions.contains(&"open_ssh"));
}

#[tokio::test]
async fn vps_expired_certificate_blocks_cached_status_before_diagnosis() {
    use super::super::{Workstation, vps_status};
    use tauri::Manager;
    let (mut p, remote, server) = active_server().await;
    let state = Arc::new(Controller::default());
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    net.route_vps(p.private_peer(&remote), false).await.unwrap();
    p.root = Some(b"root".to_vec());
    let mut confirmed = super::install::pending();
    confirmed["https"]["ip"] = serde_json::json!("127.0.0.1");
    confirmed["https"]["status"] = serde_json::json!("confirmed");
    p.accept_diagnosis(serde_json::from_value(confirmed).unwrap())
        .unwrap();
    p.workstation = Workstation::Ok;
    p.published = true;
    p.ssh_checked = true;
    p.remembered = true;
    p.expires = Some(i64::MAX);
    let current = state.set(Some("sample"), &p, "ready");
    assert!(current.published && current.address.is_some());
    assert_eq!(
        serde_json::to_value(&current).unwrap()["certificate_expires"],
        i64::MAX
    );
    // Петлевой адрес тестового сервера нельзя включить в настоящее приглашение.
    locked(&state.progress).as_mut().unwrap().1.invitation = Some("MW1.example".into());
    p.expires = Some(1);
    p.save(data).unwrap();
    let app = tauri::test::mock_app();
    app.manage(net);
    app.manage(state.clone());
    grants(&server, &p, 2).await;
    for cached in [true, false] {
        if !cached {
            *locked(&state.progress) = None;
        }
        let status = vps_status(app.state(), app.state(), Some("sample".into()))
            .await
            .unwrap()
            .unwrap();
        assert!(
            !status.published && status.invitation.is_none(),
            "cached={cached}"
        );
        assert!(status.address.is_none() && status.code.is_none());
        assert_eq!(status.workstation, Workstation::Unchecked);
        assert_ne!(status.https.unwrap().local, "ok");
        assert_eq!(status.route, Some(Route::Ssh));
        assert!(status.remembered && status.actions.contains(&"diagnose"));
        assert_eq!(status.ssh_checked, cached);
    }
    assert!(server.api.lock().await.is_empty());
    assert!(server.sftp.0.lock().await.is_empty());
    assert_eq!(server.scripts.load(Ordering::SeqCst), 0);
    let saved = Profile::read(data).unwrap().unwrap();
    assert_eq!(saved.proof, p.proof);
    assert_eq!(saved.root, p.root);
    assert!(saved.renewal_due(2));
}

#[tokio::test]
async fn vps_expired_certificate_cannot_forget_ssh_before_diagnosis() {
    use keyring::{Entry, mock::MockCredential};
    use tauri::Manager;
    let (mut p, remote, server) = active_server().await;
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    net.route_vps(p.private_peer(&remote), false).await.unwrap();
    p.root = Some(b"root".to_vec());
    p.published = true;
    p.remembered = true;
    p.expires = Some(1);
    p.save(data).unwrap();
    let app = tauri::test::mock_app();
    let state = Arc::new(Controller::default());
    *locked(&state.active) = Some(remote.clone());
    app.manage(net);
    app.manage(state.clone());
    grants(&server, &p, 1).await;
    let saved = Arc::new(Entry::new_with_credential(Box::new(
        MockCredential::default(),
    )));
    secrets::write(&saved, "example").unwrap();
    let events = super::super::diagnostics::capture(async {
        let result = secrets::TEST_ENTRY
            .scope(
                (secrets::account(&p.id, &p.proof), saved.clone()),
                super::super::vps_forget(
                    app.state(),
                    app.state(),
                    Some("sample".into()),
                    p.id.clone(),
                    Some("ac".repeat(16)),
                ),
            )
            .await;
        assert_eq!(result.err().as_deref(), Some("needs_connection"));
    })
    .await;
    assert!(
        events
            .iter()
            .any(|(failed, text)| *failed && text.contains("needs_connection"))
    );
    assert_eq!(
        saved.get_secret().as_deref().ok(),
        Some(b"example".as_slice())
    );
    assert!(Profile::read(data).unwrap().unwrap().remembered);
    assert!(Arc::ptr_eq(
        &state.remote(&p).await.unwrap().session,
        &remote.session
    ));
}

#[tokio::test]
async fn journal_switch_reports_the_final_https_check_without_failing_the_ssh_route() {
    use super::super::{Workstation, diagnostics, vps_https};
    use serde_json::json;
    use tauri::Manager;
    let (mut p, remote, server) = active_server().await;
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    net.route_vps(p.private_peer(&remote), false).await.unwrap();
    let state = Arc::new(Controller::default());
    *locked(&state.active) = Some(remote);
    let app = tauri::test::mock_app();
    app.manage(net);
    app.manage(state);
    // У тестового центра неверный сертификат. Отказ с рабочего места
    // происходит до сокета и не зависит от того, занят ли порт.
    p.root = Some(b"root".to_vec());
    p.save(data).unwrap();
    for (local, workstation, cause, id) in [
        ("ok", Workstation::Failed, "tls/verify", "12".repeat(16)),
        (
            "failed",
            Workstation::Unchecked,
            "certificate/expired",
            "34".repeat(16),
        ),
    ] {
        grants(&server, &p, 3).await;
        let mut reply = super::install::pending();
        reply["https"]["ip"] = json!("127.0.0.1");
        reply["https"]["local"] = json!(local);
        if local == "failed" {
            reply["https"]["issue"] = json!({"stage":"certificate","code":"expired",
                "resource":"https","source":"server","checked_at":1});
        }
        *server.diagnosis.lock().await = Some(serde_json::to_vec(&reply).unwrap());
        let events = diagnostics::capture(async {
            let status = vps_https(
                app.state(),
                app.state(),
                Some("sample".into()),
                p.id.clone(),
                Some(id.clone()),
                serde_json::from_value(json!({"kind":"diagnose"})).unwrap(),
            )
            .await
            .unwrap();
            assert_eq!(status.stage, "ready");
            assert!(status.ssh_checked && !status.published);
            assert_eq!(status.route, Some(Route::Ssh));
            assert_eq!(status.workstation, workstation);
            assert_eq!(status.support_id.as_deref(), Some(id.as_str()));
        })
        .await;
        assert!(
            events
                .iter()
                .any(|(failed, text)| *failed && text.contains(cause))
        );
        let (failed, end) = events.last().unwrap();
        assert!(
            *failed && end.contains("pending") && end.contains("SSH"),
            "{end}"
        );
        if workstation == Workstation::Failed {
            assert!(end.contains("HTTPS с рабочего места failed"), "{end}");
        }
        assert!(end.contains(&format!("HTTPS на сервере {local}")), "{end}");
        assert!(!end.contains("выполнено"));
        assert_eq!(Profile::read(data).unwrap().unwrap().support_id, Some(id));
    }
}

#[tokio::test]
async fn vps_ca_change_invalidates_cached_invitation_and_review_even_after_rejection() {
    use tauri::Manager;
    let (mut p, remote, server) = active_server().await;
    let state = Arc::new(Controller::default());
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    net.route_vps(p.private_peer(&remote), false).await.unwrap();
    *locked(&state.active) = Some(remote);
    p.published = true;
    p.root = Some(b"root".to_vec());
    p.workstation = super::super::Workstation::Ok;
    p.save(data).unwrap();
    crate::support::maintenance(async {
        crate::support::authorize_maintenance(Some(format!("vps-legacy-{}", p.id))).unwrap();
        state.offer(Some("sample"), &p).unwrap();
    })
    .await;
    // Петлевой адрес тестового сервера нельзя включить в настоящее приглашение.
    locked(&state.progress).as_mut().unwrap().1.invitation = Some("MW1.example".into());
    let app = tauri::test::mock_app();
    app.manage(net.clone());
    app.manage(state.clone());
    grants(&server, &p, 3).await;
    let mut response = super::install::pending();
    response["https"]["ip"] = serde_json::json!("127.0.0.1");
    response["https"]["status"] = serde_json::json!("confirmed");
    response["https"]["ca_sha256"] = serde_json::json!("cc".repeat(32));
    *server.diagnosis.lock().await = Some(serde_json::to_vec(&response).unwrap());
    let selection = serde_json::from_str(r#"{"kind":"diagnose"}"#).unwrap();
    let result = state
        .access_https(&net, Some("sample"), &p.id, selection)
        .await;
    assert_eq!(result.err().as_deref(), Some("wrong_server"));
    let status = super::super::vps_status(app.state(), app.state(), Some("sample".into()))
        .await
        .unwrap()
        .unwrap();
    assert!(!status.published && status.invitation.is_none());
    assert!(status.review_id.is_none() && locked(&state.review).is_none());
    assert_eq!(status.problem.as_deref(), Some("wrong_server"));
    assert!(!Profile::read(data).unwrap().unwrap().published);
}

#[tokio::test]
async fn vps_launch_binds_the_ui_to_the_verified_private_route_on_expiry() {
    use super::super::Transport;
    use keyring::{Entry, mock::MockCredential};
    let (mut p, _, server) = active_server().await;
    p.route = Some(Route::Https);
    p.published = true;
    p.remembered = true;
    p.root = Some(b"root".to_vec());
    p.expires = Some(1);
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    let public = p.public_peer().unwrap();
    net.route_vps(public.clone(), false).await.unwrap();
    p.save(data).unwrap();
    drop(net);
    server
        .api
        .lock()
        .await
        .extend([server_info(&p.id), server_info(&p.id)]);
    let saved = Arc::new(Entry::new_with_credential(Box::new(
        MockCredential::default(),
    )));
    let password = secrets::encode(&Credential::Password("valid-example".into()), None)
        .await
        .unwrap();
    secrets::write(&saved, &password).unwrap();
    let running = secrets::TEST_ENTRY
        .scope(
            (secrets::account(&p.id, &p.proof), saved),
            crate::launch::start(data, data),
        )
        .await
        .unwrap();
    let peer = running.network.vps_peer().await.unwrap();
    assert!(matches!(peer.vps, Some(Transport::Private { .. })));
    assert_ne!(peer.profile(), public.profile());
    assert_eq!(running.profile, Some(peer.profile()));
    let addr = running
        .url
        .trim_start_matches("http://")
        .trim_end_matches('/');
    let mut conn = tokio::net::TcpStream::connect(addr).await.unwrap();
    conn.write_all(
        format!("GET /api/v1/server-info HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )
    .await
    .unwrap();
    let mut reply = String::new();
    conn.read_to_string(&mut reply).await.unwrap();
    assert!(
        reply.starts_with("HTTP/1.1 200") && reply.contains(&p.id),
        "{reply}"
    );
    running.shutdown().await.unwrap();
    assert_eq!(server.scripts.load(Ordering::SeqCst), 0);
    assert!(server.api.lock().await.is_empty());
}

#[tokio::test]
async fn vps_restart_after_failed_activation_links_attempts_without_changing_the_transfer() {
    let (mut p, remote, _) = active_server().await;
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    p.transfer = true;
    p.phase = Phase::Activating;
    p.support_id = Some("ab".repeat(16));
    p.save(data).unwrap();
    net.route_vps(p.private_peer(&remote), true).await.unwrap();
    for _ in 0..2 {
        assert_eq!(
            super::super::resume_owner(&net).await,
            Err("needs_connection".into())
        );
        let next = Profile::read(data).unwrap().unwrap();
        assert_eq!(next.previous_support_id, p.support_id);
        assert_ne!(next.support_id, p.support_id);
        assert_eq!(next.attempt, p.attempt);
        assert_eq!(next.problem.as_deref(), Some("needs_connection"));
        assert_eq!(next.phase, Phase::Activating);
        p = next;
    }
}

#[tokio::test]
async fn vps_background_renewal_warns_and_discards_unverified_ssh_before_publish() {
    use tauri::Manager;
    for problem in ["retry", "wrong_server"] {
        let (mut p, remote, server) = active_server().await;
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let net = Network::start(data, data, None, crate::network::Settings::default()).await;
        net.route_vps(p.private_peer(&remote), false).await.unwrap();
        p.root = Some(b"root".to_vec());
        p.published = true;
        p.tls_port = 18443;
        p.expires = Some(1);
        p.save(data).unwrap();
        let state = Arc::new(Controller::default());
        *locked(&state.active) = Some(remote);
        let app = tauri::test::mock_app();
        app.manage(net);
        app.manage(state.clone());
        grants(&server, &p, 1).await;
        if problem == "retry" {
            server.close_only_channel.store(true, Ordering::SeqCst);
        } else {
            let mut other = super::install::pending();
            other["install_id"] = serde_json::json!("bb".repeat(16));
            *server.start_status.lock().await = Some(serde_json::to_vec(&other).unwrap());
        }
        let warn = super::super::vps_maintain(app.state(), app.state(), "sample".into())
            .await
            .unwrap();
        let saved = Profile::read(data).unwrap().unwrap();
        assert_eq!(saved.problem.as_deref(), Some(problem));
        assert!(warn && saved.expires == Some(1));
        assert!(server.renewal.lock().await.steps.is_empty());
        assert!(server.sftp.0.lock().await.is_empty());
        assert!(locked(&state.active).is_none());
    }
}

#[tokio::test]
async fn vps_background_renewal_lost_reply_keeps_verified_ssh_for_the_next_diagnosis() {
    use super::super::{Workstation, identity, vps_maintain};
    use keyring::{Entry, mock::MockCredential};
    use mw_core::Clock;
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use tauri::Manager;
    use tokio_rustls::{
        TlsAcceptor,
        rustls::{ServerConfig, pki_types::PrivatePkcs8KeyDer},
    };

    let (mut p, remote, server) = active_server().await;
    let now = mw_core::SystemClock.now_utc().timestamp();
    let ca = identity::Authority::generate(now).unwrap();
    let root = ca.der().unwrap();
    let key = rcgen::KeyPair::generate().unwrap();
    let csr = rcgen::CertificateParams::default()
        .serialize_request(&key)
        .unwrap();
    let leaf = ca.issue(Ipv4Addr::LOCALHOST, now, csr.der()).unwrap();
    let config = ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![leaf.der.into(), root.clone().into()],
        PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
    )
    .unwrap();
    let addresses: Vec<std::net::SocketAddr> = (18444..=18452)
        .map(|port| (Ipv4Addr::LOCALHOST, port).into())
        .collect();
    let listener = TcpListener::bind(addresses.as_slice()).await.unwrap();
    p.tls_port = listener.local_addr().unwrap().port();
    let info = server_info(&p.id);
    let https = tokio::spawn(async move {
        let tls = TlsAcceptor::from(Arc::new(config));
        for _ in 0..3 {
            let (socket, _) = listener.accept().await.unwrap();
            let mut socket = tls.accept(socket).await.unwrap();
            let mut request = vec![];
            while !request.ends_with(b"\r\n\r\n") {
                request.push(socket.read_u8().await.unwrap());
            }
            assert!(request.starts_with(b"GET /api/v1/server-info "));
            socket
                .write_all(format!("HTTP/1.1 {info}").as_bytes())
                .await
                .unwrap();
        }
    });
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    net.route_vps(p.private_peer(&remote), false).await.unwrap();
    let state = Arc::new(Controller::default());
    *locked(&state.active) = Some(remote.clone());
    let app = tauri::test::mock_app();
    app.manage(net.clone());
    app.manage(state.clone());
    p.root = Some(root.clone());
    p.expires = Some(now + 600);
    p.published = true;
    p.save(data).unwrap();
    let mut reply = super::install::pending();
    reply["tls_port"] = json!(p.tls_port);
    reply["inspection"]["https_port"] = json!(p.tls_port);
    reply["https"]["https_port"] = json!(p.tls_port);
    reply["https"]["ip"] = json!("127.0.0.1");
    reply["https"]["status"] = json!("confirmed");
    reply["https"]["ca_sha256"] = json!(p.root_hash());
    *server.start_status.lock().await = Some(serde_json::to_vec(&reply).unwrap());
    *server.diagnosis.lock().await = Some(serde_json::to_vec(&reply).unwrap());
    reply["ca_data"] = json!(identity::pem(&root));
    *server.renewal.lock().await = Renewal {
        reply,
        csr: csr.der().to_vec(),
        steps: vec![],
    };
    grants(&server, &p, 4).await;
    // В тестовом хранилище есть только ключ центра. Реквизиты SSH не запоминали.
    let entry = Arc::new(Entry::new_with_credential(Box::new(
        MockCredential::default(),
    )));
    secrets::write(&entry, &serde_json::to_string(&ca).unwrap()).unwrap();
    let account = format!("ca-{}", hex::encode(Sha256::digest(p.id.as_bytes())));
    let warn = secrets::TEST_ENTRY
        .scope(
            (account, entry),
            vps_maintain(app.state(), app.state(), "sample".into()),
        )
        .await
        .unwrap();
    assert_eq!(
        server.renewal.lock().await.steps,
        ["export_ca", "diagnose", "publish", "diagnose"]
    );
    let saved = Profile::read(data).unwrap().unwrap();
    assert_eq!(saved.problem.as_deref(), Some("retry"));
    assert_eq!(saved.workstation, Workstation::Ok);
    assert!(saved.published && !saved.remembered);
    assert!(saved.expires.is_some_and(|end| end > now + 30 * 86400));
    assert!(saved.expected_certificate.is_none() && !saved.renewal_due(now));
    assert!(!warn);
    assert!(server.api.lock().await.is_empty());

    *server.diagnosis.lock().await =
        Some(serde_json::to_vec(&server.renewal.lock().await.reply).unwrap());
    grants(&server, &p, 3).await;
    let selection = serde_json::from_str(r#"{"kind":"diagnose"}"#).unwrap();
    let status = state
        .access_https(&net, Some("sample"), &p.id, selection)
        .await
        .unwrap();
    assert!(status.published && status.ssh_checked);
    assert!(Arc::ptr_eq(
        &state.remote(&p).await.unwrap().session,
        &remote.session
    ));
    assert_eq!(server.passwords.load(Ordering::SeqCst), 1);
    assert!(server.api.lock().await.is_empty());
    tokio::time::timeout(Duration::from_secs(5), https)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn vps_lost_cancel_response_reconnects_rechecks_and_never_resends() {
    check_lost_cancel_response(true).await;
}

#[tokio::test]
async fn vps_lost_cancel_response_reuses_live_ssh_without_saved_login() {
    check_lost_cancel_response(false).await;
}

async fn check_lost_cancel_response(disconnect: bool) {
    use super::super::{Action, Selection};
    use keyring::{Entry, mock::MockCredential};
    let (mut p, remote, server) = active_server().await;
    let state = Controller::default();
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    server
        .close_only_channel
        .store(!disconnect, Ordering::SeqCst);
    p.remembered = disconnect;
    p.ssh_checked = true;
    p.root = Some(b"root".to_vec());
    let mut pending = super::install::pending();
    pending["https"]["local"] = serde_json::json!("failed");
    pending["https"]["ip"] = serde_json::json!("127.0.0.1");
    p.accept_diagnosis(serde_json::from_value(pending.clone()).unwrap())
        .unwrap();
    p.save(data).unwrap();
    net.route_vps(p.private_peer(&remote), false).await.unwrap();
    *locked(&state.active) = Some(remote.clone());
    let status = crate::support::maintenance(async {
        crate::support::authorize_maintenance(Some(format!("vps-legacy-{}", p.id))).unwrap();
        state.offer(Some("sample"), &p).unwrap()
    })
    .await;
    assert!(status.actions.contains(&"cancel"));
    *server.diagnosis.lock().await = Some(serde_json::to_vec(&pending).unwrap());
    grants(&server, &p, 5).await;
    let selection = Selection {
        kind: Action::Cancel,
        review_id: status.review_id,
        endpoint: p.https.as_ref().unwrap().endpoint(),
    };
    let saved = Arc::new(Entry::new_with_credential(Box::new(
        MockCredential::default(),
    )));
    if disconnect {
        let password = secrets::encode(&Credential::Password("valid-example".into()), None)
            .await
            .unwrap();
        secrets::write(&saved, &password).unwrap();
    }
    let result = secrets::TEST_ENTRY
        .scope(
            (secrets::account(&p.id, &p.proof), saved),
            state.access_https(&net, Some("sample"), &p.id, selection),
        )
        .await;
    assert_eq!(server.cancels.load(Ordering::SeqCst), 1);
    let status = result.unwrap();
    assert!(!status.published && status.ssh_checked);
    assert_eq!(status.https.unwrap().status, "off");
    assert_eq!(
        server.passwords.load(Ordering::SeqCst),
        if disconnect { 2 } else { 1 }
    );
    assert!(server.api.lock().await.is_empty());
    assert!(server.diagnosis.lock().await.is_none());
    let fresh = state.remote(&p).await.unwrap();
    assert_eq!(fresh.session.proof, p.proof);
    assert_eq!(Arc::ptr_eq(&fresh.session, &remote.session), !disconnect);
    let mut saved = Profile::read(data).unwrap().unwrap();
    assert_eq!(saved.https.as_ref().unwrap().status, "off");
    assert_eq!(status.problem, None);
    assert!(status.issue.is_none() && status.actions.contains(&"publish"));
    assert!(saved.problem.is_none() && saved.issue.is_none());

    // Старый профиль с потерянным ответом должен разблокироваться и после перезапуска.
    saved.problem = Some("retry".into());
    saved.issue = Some(Box::new(super::super::Issue::client(
        "cancel", "retry", "https",
    )));
    saved.support_id = Some("ab".repeat(16));
    saved.save(data).unwrap();
    let reopened = Controller::default();
    *locked(&reopened.active) = Some(fresh);
    let mut off = super::install::examined();
    off["tls_port"] = serde_json::json!(18443);
    off["https"]["rollback"] = serde_json::json!("ok");
    *server.diagnosis.lock().await = Some(serde_json::to_vec(&off).unwrap());
    grants(&server, &p, 3).await;
    let diagnose = serde_json::from_str(r#"{"kind":"diagnose"}"#).unwrap();
    let status = crate::support::scope(
        &"cd".repeat(16),
        reopened.access_https(&net, Some("sample"), &p.id, diagnose),
    )
    .await
    .unwrap();
    assert_eq!(status.problem, None);
    assert!(status.issue.is_none() && status.actions.contains(&"publish"));
    assert_eq!(status.previous_support_id, saved.support_id);
    assert_eq!(server.cancels.load(Ordering::SeqCst), 1);
    assert!(Profile::read(data).unwrap().unwrap().problem.is_none());

    off["https"]["rollback"] = serde_json::json!("failed");
    off["https"]["rollback_issue"] = serde_json::json!({"stage":"rollback","code":"changed",
        "source":"server","checked_at":100,"resource":"ufw"});
    *server.diagnosis.lock().await = Some(serde_json::to_vec(&off).unwrap());
    grants(&server, &p, 3).await;
    let diagnose = serde_json::from_str(r#"{"kind":"diagnose"}"#).unwrap();
    let status = reopened
        .access_https(&net, Some("sample"), &p.id, diagnose)
        .await
        .unwrap();
    assert_eq!(status.problem.as_deref(), Some("publish_failed"));
    assert_eq!(status.issue.unwrap().stage, "rollback");
}

#[tokio::test]
async fn vps_lost_private_session_reports_changed_host_before_login_or_history() {
    use super::super::{Transport, diagnostics};
    use keyring::{Entry, mock::MockCredential};
    use tauri::Manager;
    let first = key();
    let other = key();
    let (target, server) = start(
        vec![
            first.clone(),
            first,
            other.clone(),
            other.clone(),
            other.clone(),
            other.clone(),
            other.clone(),
            other,
        ],
        false,
    )
    .await;
    let proof = ssh::probe_host(target).await.unwrap();
    let password = Credential::Password("valid-example".into());
    let session = ssh::connect(&proof, &password).await.unwrap();
    let remote = Remote::new(Arc::new(session), Some("example-sudo".into()))
        .await
        .unwrap();
    let mut profile = Profile::new(proof.clone(), false, false).unwrap();
    profile.phase = Phase::Active;
    profile.remembered = true;
    profile.route = Some(Route::Ssh);
    let data = tempfile::tempdir().unwrap();
    let path = data.path();
    profile.save(path).unwrap();
    let net = Network::start(path, path, None, crate::network::Settings::default()).await;
    net.route_vps(profile.private_peer(&remote), false)
        .await
        .unwrap();
    grants(&server, &profile, 1).await;
    assert!(
        net.support_authorized_profile(Some("sample"))
            .await
            .is_some()
    );
    assert!(remote.session.exec("disconnect-test", &[]).await.is_err());
    let saved = Arc::new(Entry::new_with_credential(Box::new(
        MockCredential::default(),
    )));
    secrets::write(&saved, &secrets::encode(&password, None).await.unwrap()).unwrap();
    let account = secrets::account(&profile.id, &proof);
    let events = diagnostics::capture(secrets::TEST_ENTRY.scope((account, saved), async {
        let reopened = Network::start(
            path,
            path,
            None,
            crate::network::Settings::read(path).unwrap(),
        )
        .await;
        for network in [net, reopened] {
            let app = tauri::test::mock_app();
            app.manage(network.clone());
            app.manage(Arc::new(Controller::default()));
            let action = serde_json::from_str(r#"{"kind":"diagnose"}"#).unwrap();
            let result = super::super::vps_https(
                app.state(),
                app.state(),
                Some("sample".into()),
                profile.id.clone(),
                None,
                action,
            )
            .await;
            assert_eq!(result.err().as_deref(), Some("host_changed"));
            let status =
                super::super::vps_status(app.state(), app.state(), Some("sample".into())).await;
            assert_eq!(status.err().as_deref(), Some("host_changed"));
            assert_eq!(
                network.support_authorized_profile(Some("sample")).await,
                None
            );
            let peer = network.vps_peer().await.unwrap();
            assert!(matches!(peer.vps,Some(Transport::Private{tunnel,..}) if tunnel.proof==proof));
        }
    }))
    .await;
    assert!(events.iter().any(|(failed, text)| *failed
        && text.contains(&proof.fingerprint)
        && text.contains("получен SHA256:")));
    assert_eq!(server.passwords.load(Ordering::SeqCst), 1);
    assert!(server.api.lock().await.is_empty());
    assert!(server.sftp.0.lock().await.is_empty());
    assert_eq!(Profile::read(path).unwrap().unwrap().proof, proof);
}

#[tokio::test]
async fn vps_disconnected_session_is_never_reused_after_ssh_recovers() {
    let (p, remote, _) = active_server().await;
    let state = Controller::default();
    *locked(&state.active) = Some(remote.clone());
    assert!(remote.session.exec("disconnect-test", &[]).await.is_err());
    assert_eq!(
        state.remote(&p).await.err().as_deref(),
        Some("needs_connection")
    );
    assert!(locked(&state.active).is_none());
    let session = ssh::connect(&p.proof, &Credential::Password("valid-example".into()))
        .await
        .unwrap();
    let fresh = Remote::new(Arc::new(session), Some("example-sudo".into()))
        .await
        .unwrap();
    *locked(&state.active) = Some(fresh);
    assert!(
        state
            .remote(&p)
            .await
            .unwrap()
            .inspect(true)
            .await
            .unwrap()
            .ok
    );
}

#[tokio::test]
async fn vps_access_allows_only_scoped_maintenance_for_verified_legacy_releases() {
    let (p, remote, server) = active_server().await;
    let peer = p.private_peer(&remote);
    for version in [
        "0.1.6", "0.1.7", "0.1.8", "0.1.9", "0.1.10", "0.2.1", "0.2.2",
    ] {
        server.api.lock().await.extend([
            version_info(&p.id, version),
            "204 No Content\r\n\r\n".into(),
        ]);
        crate::support::maintenance(async {
            assert_eq!(peer.vps_rights("sample", &p.id).await, Ok(()), "{version}");
            assert_eq!(
                crate::support::maintenance_profile(),
                Some(format!("vps-legacy-{}", p.id))
            );
        })
        .await;
    }
}

#[tokio::test]
async fn vps_access_requires_matching_valid_ids_except_on_verified_legacy_releases() {
    let (p, remote, server) = active_server().await;
    let peer = p.private_peer(&remote);
    for (version, scope) in [
        ("0.2.3", ""),
        ("0.2.3", "bad"),
        ("0.1.5", ""),
        ("0.1.11", ""),
        ("0.2.0", ""),
        ("0.2.1", "bad"),
        ("0.2.1", "abababababababababababababababab"),
        ("0.2.2", "bad"),
    ] {
        let header = if scope.is_empty() {
            String::new()
        } else {
            format!("x-mw-support-scope: {scope}\r\n")
        };
        let info =
            version_info(&p.id, version).replace("200 OK\r\n", &format!("200 OK\r\n{header}"));
        server
            .api
            .lock()
            .await
            .extend([info, format!("204 No Content\r\n{header}\r\n")]);
        assert_eq!(
            peer.vps_rights("sample", &p.id).await,
            Err("denied".into()),
            "{version} {scope}"
        );
        server.api.lock().await.clear();
    }
    grants(&server, &p, 1).await;
    peer.vps_rights("sample", &p.id).await.unwrap();
}

#[tokio::test]
async fn vps_diagnose_keeps_ssh_and_rejects_lost_rights_before_any_publication() {
    use super::super::{Controller, Network, Phase, Profile, Remote, Route, Selection, locked};
    use serde_json::json;
    let (target, server) = start(vec![key(); 2], false).await;
    let proof = ssh::probe_host(target).await.unwrap();
    let session = ssh::connect(&proof, &Credential::Password("valid-example".into()))
        .await
        .unwrap();
    let remote = Remote::new(Arc::new(session), Some("example-sudo".into()))
        .await
        .unwrap();
    let mut profile = Profile::new(proof, true, true).unwrap();
    profile.id = "aa".repeat(16);
    profile.phase = Phase::Active;
    profile.version = Some("0.2.2".into());
    profile.problem = Some("publish_failed".into());
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    profile.save(data).unwrap();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    net.route_vps(profile.private_peer(&remote), true)
        .await
        .unwrap();
    let state = Controller::default();
    *locked(&state.active) = Some(remote);
    let response = serde_json::to_vec(&super::install::examined()).unwrap();
    *server.diagnosis.lock().await = Some(response.clone());
    for _ in 0..3 {
        server
            .api
            .lock()
            .await
            .extend([server_info(&profile.id), "204 No Content\r\n\r\n".into()]);
    }
    let action: Selection = serde_json::from_value(json!({"kind":"diagnose"})).unwrap();
    let status = state
        .access_https(&net, Some("sample"), &profile.id, action)
        .await
        .unwrap();
    assert!(status.ssh_checked && !status.published);
    assert_eq!(status.route, Some(Route::Ssh));
    assert_eq!(status.problem.as_deref(), Some("publish_failed"));
    assert!(status.actions.contains(&"publish"));
    let request: serde_json::Value = serde_json::from_slice(&server.sftp.0.lock().await).unwrap();
    assert_eq!(request["install_id"], profile.id);
    assert!(
        request["operation_id"]
            .as_str()
            .is_some_and(super::super::valid_id)
    );
    assert_eq!(request.as_object().unwrap().len(), 2);
    *server.diagnosis.lock().await = Some(response);
    server.api.lock().await.extend([
        server_info(&profile.id),
        "204 No Content\r\n\r\n".into(),
        server_info(&profile.id),
        "403 Forbidden\r\nContent-Length: 0\r\n\r\n".into(),
    ]);
    let action: Selection =
        serde_json::from_value(json!({"kind":"publish","review_id":status.review_id,
        "endpoint":{"ip":"127.0.0.1","bind":"10.0.0.2","source":"10.0.0.0/24","https_port":18443}}))
        .unwrap();
    assert_eq!(
        state
            .access_https(&net, Some("sample"), &profile.id, action)
            .await
            .err()
            .as_deref(),
        Some("denied")
    );
    assert!(server.diagnosis.lock().await.is_some());
    assert!(Profile::read(data).unwrap().unwrap().root.is_none());
    // У 0.2.2 нет идентификатора базы. Разрешены только собственные
    // технические события подтверждённой установки после входа администратора.
    let id = &profile.id;
    let scope = "ab".repeat(16);
    let header = format!("x-mw-support-scope: {scope}\r\n");
    let old = server_info(id);
    let new = old.replace("0.2.2", "0.2.3");
    let other = server_info(&"ef".repeat(16));
    let current = new.replace("200 OK\r\n", &format!("200 OK\r\n{header}"));
    let accepted = "204 No Content\r\n\r\n";
    let denied = "403 Forbidden\r\nContent-Length: 0\r\n\r\n";
    server.api.lock().await.extend([
        old.clone(),
        accepted.into(),
        old.clone(),
        denied.into(),
        old,
        "204 No Content\r\nx-mw-support-scope: bad\r\n\r\n".into(),
        new,
        accepted.into(),
        current.clone(),
        format!("204 No Content\r\n{header}\r\n"),
        current,
        format!(
            "204 No Content\r\nx-mw-support-scope: {}\r\n\r\n",
            "ff".repeat(16)
        ),
        other,
    ]);
    assert_eq!(net.support_authorized_profile(None).await, None);
    let token = Some("sample");
    assert_eq!(
        net.support_authorized_profile(token).await,
        Some(format!("vps-legacy-{id}"))
    );
    assert_eq!(net.support_authorized_profile(token).await, None);
    assert_eq!(net.support_authorized_profile(token).await, None);
    assert_eq!(net.support_authorized_profile(token).await, None);
    assert_eq!(
        net.support_authorized_profile(token).await,
        Some(format!("vps-{id}-{scope}"))
    );
    assert_eq!(net.support_authorized_profile(token).await, None);
    assert_eq!(net.support_authorized_profile(token).await, None);
}

#[tokio::test]
async fn vps_access_over_saved_tunnel_rechecks_rights_and_identity_before_the_token() {
    use super::super::{Profile, Remote};
    let (target, server) = start(vec![key(); 2], false).await;
    let proof = ssh::probe_host(target).await.unwrap();
    let session = ssh::connect(&proof, &Credential::Password("valid-example".into()))
        .await
        .unwrap();
    let remote = Remote::new(Arc::new(session), Some("example-sudo".into()))
        .await
        .unwrap();
    let p = Profile::new(proof, true, false).unwrap();
    let peer = p.private_peer(&remote);
    let info = server_info;
    server.api.lock().await.extend([
        info(&p.id),
        "204 No Content\r\n\r\n".into(),
        info(&p.id),
        "403 Forbidden\r\nContent-Length: 0\r\n\r\n".into(),
        info(&"cc".repeat(16)),
    ]);
    peer.vps_rights("sample", &p.id).await.unwrap();
    assert_eq!(peer.vps_rights("sample", &p.id).await, Err("denied".into()));
    assert_eq!(
        peer.vps_rights("sample", &p.id).await,
        Err("wrong_server".into())
    );
}

#[tokio::test]
async fn inspect_and_status_fit_an_ssh_request_and_keep_sudo_separate() {
    use super::super::{Remote, diagnostics};
    let (target, server) = start(vec![key(); 2], false).await;
    let proof = ssh::probe_host(target).await.unwrap();
    let session = ssh::connect(&proof, &Credential::Password("valid-example".into()))
        .await
        .unwrap();
    let events = diagnostics::capture(async {
        let remote = Remote::new(Arc::new(session), Some("example-sudo".into()))
            .await
            .unwrap();
        for status in [false, true] {
            assert!(remote.inspect(status).await.unwrap().ok);
        }
    })
    .await;
    let len = server.scripts.load(Ordering::SeqCst);
    assert!((1..=32700).contains(&len), "SSH exec: {len}");
    assert!(
        events
            .iter()
            .all(|(_, text)| !text.contains("example-sudo") && !text.contains("base64"))
    );
}

#[tokio::test]
async fn transfer_survives_rekey() {
    let limits = russh::Limits {
        rekey_read_limit: 64 * 1024,
        rekey_write_limit: 64 * 1024,
        ..Default::default()
    };
    let (target, server) = start_with_limits(vec![key(); 2], false, limits).await;
    let proof = ssh::probe_host(target).await.unwrap();
    let session = ssh::connect(&proof, &Credential::Password("valid-example".into()))
        .await
        .unwrap();
    let bytes = vec![42; 1024 * 1024];
    session.upload("large", &bytes).await.unwrap();
    assert!(!session.closed());
    assert!(*server.sftp.0.lock().await == bytes);
}

#[tokio::test]
async fn changed_host_gets_no_password() {
    let (target, server) = start(vec![key(), key()], false).await;
    let proof = ssh::probe_host(target).await.unwrap();
    assert!(proof.fingerprint.starts_with("SHA256:"));
    let result = ssh::connect(&proof, &Credential::Password("valid-example".into())).await;
    assert_eq!(ssh::error_code(&result.err().unwrap()), "host_changed");
    assert_eq!(server.passwords.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn sudo_denial_and_tunnel_are_independent() {
    let (target, _) = start(vec![key(); 2], false).await;
    let proof = ssh::probe_host(target).await.unwrap();
    let session = ssh::connect(&proof, &Credential::Password("valid-example".into()))
        .await
        .unwrap();
    assert!(session.direct_tcpip(5432).await.is_err());
    assert!(session.direct_tcpip(18090).await.is_err());
    let mut tunnel = session.direct_tcpip(8080).await.unwrap();
    let result = tokio::time::timeout(Duration::from_secs(3), session.exec("test-sudo", b"input"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result.status, 1);
    assert_eq!(result.stdout, b"input");
    assert_eq!(result.stderr, b"denied");
    let mut response = [0; 4];
    tunnel.write_all(b"ping").await.unwrap();
    tunnel.read_exact(&mut response).await.unwrap();
    assert_eq!(&response, b"ping");
    let mut alternate = session.direct_tcpip(18089).await.unwrap();
    alternate.write_all(b"pong").await.unwrap();
    alternate.read_exact(&mut response).await.unwrap();
    assert_eq!(&response, b"pong");
}

#[tokio::test]
async fn key_sudo_consent_and_return_check_use_an_independent_connection() {
    use super::super::{Login, return_local::check_access, vps_check, vps_probe};
    use keyring::{Entry, mock::MockCredential};
    use serde_json::json;
    use tauri::Manager;
    for (_, db) in mw_db::testing::all_backends().await {
        let (target, server) = start(vec![key(); 12], true).await;
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let path = dir.join("id_ed25519");
        std::fs::write(&path, keys::generate().unwrap().as_bytes()).unwrap();
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let net = Network::start(dir, dir, Some(core), crate::network::Settings::default()).await;
        let state = Arc::new(Controller::default());
        let app = tauri::test::mock_app();
        app.manage(net);
        app.manage(state.clone());
        vps_probe(
            app.state(),
            app.state(),
            None,
            target,
            false,
            false,
            None,
            None,
        )
        .await
        .unwrap();
        let mut p = {
            let mut guard = state.draft.lock().await;
            let draft = guard.as_mut().unwrap();
            draft.key = Some(path);
            draft.profile.clone()
        };
        let account = secrets::account(&p.id, &p.proof);
        let saved = Arc::new(Entry::new_with_credential(Box::new(
            MockCredential::default(),
        )));
        let mut reply = super::install::examined();
        reply["state"] = json!("empty");
        reply["install_id"] = json!("");
        reply["tls_port"] = json!(18443);
        let inspect = || async {
            *server.start_status.lock().await = Some(serde_json::to_vec(&reply).unwrap());
        };
        let id = p.id.clone();
        let check = |login, password: Option<&str>, consent| {
            vps_check(
                app.state(),
                app.state(),
                None,
                id.clone(),
                login,
                true,
                false,
                password.map(str::to_owned),
                None,
                consent,
            )
        };
        let file = || Login::KeyFile { passphrase: None };
        let events = super::super::diagnostics::capture(secrets::TEST_ENTRY.scope(
            (account, saved.clone()),
            Box::pin(async {
                assert_eq!(
                    check(file(), None, None).await.err().as_deref(),
                    Some("sudo_required")
                );
                assert_eq!(
                    check(file(), Some("wrong-sudo"), Some(true))
                        .await
                        .err()
                        .as_deref(),
                    Some("sudo_denied")
                );
                assert!(saved.get_secret().is_err());
                inspect().await;
                let view =
                    serde_json::to_value(check(file(), Some("example-sudo"), None).await.unwrap())
                        .unwrap();
                assert_eq!(view["remembered"], true);
                assert_eq!(view["return_issue"], "sudo_required");
                assert!(
                    saved.get_secret().is_err(),
                    "проверка не должна оставлять реквизиты черновика"
                );
                // Имитируем только подтверждение записи. Сервер не устанавливаем.
                {
                    let guard = state.draft.lock().await;
                    let draft = guard.as_ref().unwrap();
                    assert!(matches!(
                        draft.pending_login,
                        Some(secrets::Pending::Login(_))
                    ));
                    draft
                        .confirm_login(draft.connection.as_ref().unwrap())
                        .await
                        .unwrap();
                }
                assert!(!saved.get_password().unwrap().contains("example-sudo"));
                p.remembered = true;
                assert_eq!(
                    check_access(&p).await.err().as_deref(),
                    Some("return_access:sudo_required")
                );
                inspect().await;
                let view = serde_json::to_value(
                    check(file(), Some("example-sudo"), Some(true))
                        .await
                        .unwrap(),
                )
                .unwrap();
                assert!(view["return_issue"].is_null());
                assert!(!view.to_string().contains("example-sudo"));
                assert!(!saved.get_password().unwrap().contains("example-sudo"));
                {
                    let guard = state.draft.lock().await;
                    let draft = guard.as_ref().unwrap();
                    draft
                        .confirm_login(draft.connection.as_ref().unwrap())
                        .await
                        .unwrap();
                }
                assert!(saved.get_password().unwrap().contains("example-sudo"));
                inspect().await;
                let view = check(Login::Saved { passphrase: None }, None, None)
                    .await
                    .unwrap();
                assert!(serde_json::to_value(view).unwrap()["return_issue"].is_null());
                assert!(saved.get_password().unwrap().contains("example-sudo"));
                let fresh = check_access(&p).await.unwrap();
                assert!(!Arc::ptr_eq(
                    &fresh.session,
                    &state
                        .draft
                        .lock()
                        .await
                        .as_ref()
                        .unwrap()
                        .connection
                        .as_ref()
                        .unwrap()
                        .session
                ));
                server.reject_sftp.store(true, Ordering::SeqCst);
                assert_eq!(
                    check_access(&p).await.err().as_deref(),
                    Some("return_access:sftp_unavailable")
                );
                assert!(!dir.join("vps-return.json").exists());
                assert!(server.starts.lock().await.is_empty());
                let mut other = p.clone();
                other.proof.target.login = "other".into();
                assert_eq!(
                    check_access(&other).await.err().as_deref(),
                    Some("return_access:store_locked")
                );
                // Удалённый или заменённый файл не означает сбой хранилища.
                let file = dir.join("id_ed25519");
                std::fs::write(&file, keys::generate().unwrap().as_bytes()).unwrap();
                assert_eq!(
                    check_access(&p).await.err().as_deref(),
                    Some("return_access:key_invalid")
                );
                std::fs::remove_file(file).unwrap();
                assert_eq!(
                    check_access(&p).await.err().as_deref(),
                    Some("return_access:key_invalid")
                );
                p.remembered = false;
                assert_eq!(
                    check_access(&p).await.err().as_deref(),
                    Some("return_access:needs_connection")
                );
                let before = saved.get_secret().unwrap();
                super::super::vps_cancel(app.state(), app.state(), None, p.id.clone())
                    .await
                    .unwrap();
                assert!(state.draft.lock().await.is_none());
                assert_eq!(saved.get_secret().unwrap(), before);
            }),
        ))
        .await;
        assert!(
            events
                .iter()
                .all(|(_, line)| !line.contains("example-sudo") && !line.contains("wrong-sudo"))
        );
        assert!(
            events
                .iter()
                .any(|(_, line)| line.contains("SSH, sudo и SFTP"))
        );
        assert_eq!(server.passwords.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn old_login_is_retired_only_after_switching_endpoint() {
    use keyring::{Entry, mock::MockCredential};
    let (mut profile, _, _) = active_server().await;
    let old = profile.proof.clone();
    let entry = Arc::new(Entry::new_with_credential(Box::new(
        MockCredential::default(),
    )));
    let account = secrets::account(&profile.id, &old);
    secrets::TEST_ENTRY
        .scope((account, entry.clone()), async {
            secrets::save(
                &profile.id,
                &old,
                &Credential::Agent {
                    fingerprint: "sample".into(),
                },
                Some("example-sudo"),
            )
            .await
            .unwrap();
            profile.remembered = true;
            secrets::retire_login(&profile, &old).await.unwrap();
            assert!(entry.get_password().unwrap().contains("example-sudo"));
            profile.proof.target.login = "another".to_owned();
            secrets::retire_login(&profile, &old).await.unwrap();
            assert!(entry.get_secret().is_err());
        })
        .await;
}

#[tokio::test]
async fn an_unused_sudo_password_is_never_saved() {
    let (target, server) = start(vec![key(); 2], true).await;
    server.passwordless_sudo.store(true, Ordering::SeqCst);
    let proof = ssh::probe_host(target).await.unwrap();
    let auth = Credential::ManagedKey(keys::generate().unwrap().to_string());
    let ssh = ssh::connect(&proof, &auth).await.unwrap();
    let remote = Remote::new(Arc::new(ssh), Some("not-needed".into()))
        .await
        .unwrap();
    assert!(remote.sudo_password().is_none());
}

#[tokio::test]
async fn vps_check_preserves_sftp_diagnostics_after_successful_ssh() {
    use tauri::Manager;
    for (_, db) in mw_db::testing::all_backends().await {
        let (target, server) = start(vec![key(); 2], false).await;
        server.reject_sftp.store(true, Ordering::SeqCst);
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let net = Network::start(data, data, Some(core), crate::network::Settings::default()).await;
        let state = Arc::new(Controller::default());
        let app = tauri::test::mock_app();
        app.manage(net);
        app.manage(state.clone());
        super::super::vps_probe(
            app.state(),
            app.state(),
            None,
            target,
            false,
            false,
            None,
            None,
        )
        .await
        .unwrap();
        let id = state
            .draft
            .lock()
            .await
            .as_ref()
            .unwrap()
            .profile
            .id
            .clone();
        let events = super::super::diagnostics::capture(async {
            let result = super::super::vps_check(
                app.state(),
                app.state(),
                None,
                id,
                super::super::Login::Password {
                    password: "valid-example".into(),
                },
                false,
                false,
                None,
                Some("bc".repeat(16)),
                None,
            )
            .await;
            assert_eq!(result.err().as_deref(), Some("sftp_unavailable"));
        })
        .await;
        assert!(
            events
                .iter()
                .any(|(failed, text)| *failed && text.contains("Подключение SFTP"))
        );
        assert!(
            events
                .iter()
                .all(|(_, text)| !text.contains("valid-example"))
        );
        assert_eq!(server.scripts.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn sftp_creates_private_files_and_directories() {
    let (target, server) = start(vec![key(); 2], false).await;
    let proof = ssh::probe_host(target).await.unwrap();
    let session = ssh::connect(&proof, &Credential::Password("valid-example".into()))
        .await
        .unwrap();
    session.check_sftp().await.unwrap();
    session
        .begin_upload()
        .await
        .unwrap()
        .mkdir(".mw-example")
        .await
        .unwrap();
    session
        .upload(".mw-example/request.json", b"example")
        .await
        .unwrap();
    assert_eq!(*server.sftp.0.lock().await, b"example");
    let temp = tempfile::tempdir().unwrap();
    let local = temp.path().join("download");
    session
        .download_file(".mw-example/request.json", &local)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&local).unwrap(), b"example");
    assert!(
        session
            .download_file(".mw-example/request.json", &local)
            .await
            .is_err()
    );
    for rejected in [".mw-example/symlink", ".mw-example/resized"] {
        let destination = temp.path().join("rejected");
        assert!(session.download_file(rejected, &destination).await.is_err());
        assert!(!destination.exists());
    }
}

#[tokio::test]
async fn key_only_host_never_gets_password() {
    let (target, server) = start(vec![key(); 2], true).await;
    let proof = ssh::probe_host(target).await.unwrap();
    let result = ssh::connect(&proof, &Credential::Password("valid-example".into())).await;
    assert_eq!(ssh::error_code(&result.err().unwrap()), "key_only");
    assert_eq!(server.passwords.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn password_rejection_is_final_and_redacted() {
    let (target, server) = start(vec![key(); 2], false).await;
    let proof = ssh::probe_host(target).await.unwrap();
    let result = ssh::connect(&proof, &Credential::Password("wrong-example".into())).await;
    let message = result.err().unwrap();
    assert_eq!(ssh::error_code(&message), "password_rejected");
    assert!(!message.contains("wrong-example"));
    assert_eq!(server.passwords.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn password_and_file_work_without_system_ssh() {
    use russh::keys::ssh_key::LineEnding;
    let (target, server) = start(vec![key(); 3], false).await;
    let proof = ssh::probe_host(target).await.unwrap();
    let password = Credential::Password("valid-example".into());
    ssh::connect(&proof, &password).await.unwrap();

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("id_ed25519");
    let encrypted = key()
        .encrypt(&mut russh::keys::key::safe_rng(), "example-phrase")
        .unwrap();
    std::fs::write(
        &path,
        encrypted.to_openssh(LineEnding::LF).unwrap().as_bytes(),
    )
    .unwrap();
    assert!(keys::needs_passphrase(&path).await.unwrap());
    let credential = Credential::KeyFile {
        path,
        passphrase: Some("example-phrase".into()),
    };
    let encoded = secrets::encode(&credential, None).await.unwrap();
    assert!(!encoded.contains("example-phrase"));
    assert!(!encoded.contains("PRIVATE KEY"));
    let loaded = secrets::decode(&encoded, None).await.unwrap().ssh;
    assert_eq!(
        ssh::error_code(&keys::unlocked(&loaded).await.err().unwrap()),
        "key_locked"
    );
    let unlocked = loaded.with_passphrase(Some("example-phrase".into()));
    ssh::connect(&proof, &unlocked).await.unwrap();
    assert_eq!(server.passwords.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn remembered_file_cannot_change_after_unlock() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("id_ed25519");
    std::fs::write(&path, keys::generate().unwrap().as_bytes()).unwrap();
    let chosen = Credential::KeyFile {
        path: path.clone(),
        passphrase: None,
    };
    let encoded = secrets::encode(&chosen, None).await.unwrap();
    let loaded = secrets::decode(&encoded, None)
        .await
        .unwrap()
        .ssh
        .with_passphrase(None);
    std::fs::write(&path, keys::generate().unwrap().as_bytes()).unwrap();
    assert!(keys::unlocked(&loaded).await.is_err());
}

#[tokio::test]
async fn public_key_cannot_be_chosen() {
    let path = std::path::Path::new("id_ed25519.pub");
    let message = keys::needs_passphrase(path).await.unwrap_err();
    assert!(message.contains(".pub"));
    assert_eq!(ssh::error_code(&message), "key_public");
    let temp = tempfile::tempdir().unwrap();
    let invalid = temp.path().join("not-a-key");
    std::fs::write(&invalid, b"example").unwrap();
    let message = keys::needs_passphrase(&invalid).await.unwrap_err();
    assert_eq!(ssh::error_code(&message), "key_invalid");
}

#[test]
fn password_is_default() {
    assert_eq!(keys::AuthMethod::default(), keys::AuthMethod::Password);
}

#[tokio::test]
async fn unavailable_agent_offers_file() {
    #[cfg(unix)]
    {
        let temp = tempfile::tempdir().unwrap();
        let err = agent::from_socket(temp.path().join("missing"))
            .await
            .err()
            .unwrap();
        assert!(err.contains("файл"));
        assert_eq!(ssh::error_code(&err), "agent_unavailable");
    }
    assert!(agent::select(vec![key().public_key().clone()], "SHA256:missing").is_err());
}

#[tokio::test]
async fn other_profile_cannot_use_saved_login() {
    let (target, _) = start(vec![key(); 2], false).await;
    let proof = ssh::probe_host(target).await.unwrap();
    let mut store = std::collections::BTreeMap::new();
    let name = secrets::account("profile-1", &proof);
    let value = secrets::encode(&Credential::Password("valid-example".into()), None)
        .await
        .unwrap();
    store.insert(name.clone(), value);
    let saved = secrets::decode(&store[&name], None).await.unwrap().ssh;
    ssh::connect(&proof, &saved).await.unwrap();

    assert!(!store.contains_key(&secrets::account("profile-2", &proof)));
    let mut changed = proof.clone();
    changed.target.login = "another".into();
    assert!(!store.contains_key(&secrets::account("profile-1", &changed)));
    changed = proof.clone();
    changed.target.port = 0;
    assert!(!store.contains_key(&secrets::account("profile-1", &changed)));
    changed = proof.clone();
    changed.target.ip = Ipv4Addr::new(192, 0, 2, 1);
    assert!(!store.contains_key(&secrets::account("profile-1", &changed)));
    changed = proof;
    changed.fingerprint = "SHA256:different".into();
    assert!(!store.contains_key(&secrets::account("profile-1", &changed)));
}

#[tokio::test]
async fn locked_store_keeps_session_only() {
    use keyring::{Entry, Error, mock::MockCredential};
    let entry = Entry::new_with_credential(Box::new(MockCredential::default()));
    let credential = Credential::Password("valid-example".into());
    let value = secrets::encode(&credential, None).await.unwrap();
    let backend = entry
        .get_credential()
        .downcast_ref::<MockCredential>()
        .unwrap();
    backend.set_error(Error::Invalid("secret".into(), "hidden".into()));
    let error = secrets::write(&entry, &value).unwrap_err();
    assert!(!error.contains("hidden"));
    assert!(!error.contains("valid-example"));
    assert!(matches!(entry.get_password(), Err(Error::NoEntry)));
    let (target, _) = start(vec![key(); 2], false).await;
    let proof = ssh::probe_host(target).await.unwrap();
    ssh::connect(&proof, &credential).await.unwrap();
}

#[tokio::test]
async fn diagnostics_include_real_ssh_and_sftp_refusals() {
    let events = super::super::diagnostics::capture(async {
        let (target, _) = start(vec![key(); 3], false).await;
        let proof = ssh::probe_host(target).await.unwrap();
        assert!(
            ssh::connect(&proof, &Credential::Password("hidden-example".into()))
                .await
                .is_err()
        );
        let session = ssh::connect(&proof, &Credential::Password("valid-example".into()))
            .await
            .unwrap();
        assert!(
            session
                .upload(".mw-example/denied", b"hidden-data")
                .await
                .is_err()
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut target = proof.target;
        target.port = listener.local_addr().unwrap().port();
        drop(listener);
        assert!(ssh::probe_host(target).await.is_err());
    })
    .await;
    assert!(
        events
            .iter()
            .any(|(failed, text)| *failed && text.contains("отклонён"))
    );
    assert!(
        events
            .iter()
            .any(|(failed, text)| *failed && text.contains("SFTP"))
    );
    assert!(
        events
            .iter()
            .any(|(failed, text)| *failed && text.contains("SSH 127.0.0.1:"))
    );
    assert!(
        events
            .iter()
            .all(|(_, text)| !text.contains("hidden-") && !text.contains("valid-example"))
    );
}

#[tokio::test]
async fn vps_reinspection_retires_access_review_if_host_key_changes() {
    use tauri::Manager;
    let (mut p, remote, server) = active_server().await;
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    net.route_vps(p.private_peer(&remote), false).await.unwrap();
    p.ssh_checked = true;
    p.accept_diagnosis(serde_json::from_value(super::install::examined()).unwrap())
        .unwrap();
    p.save(data).unwrap();
    let state = Arc::new(Controller::default());
    *locked(&state.active) = Some(remote);
    let app = tauri::test::mock_app();
    app.manage(net);
    app.manage(state.clone());
    let owner = Some("sample");
    let status = crate::support::maintenance(async {
        crate::support::authorize_maintenance(Some(format!("vps-legacy-{}", p.id))).unwrap();
        state.offer(owner, &p).unwrap()
    })
    .await;
    assert!(status.actions.contains(&"publish"));
    for reviewed in [true, false] {
        if !reviewed {
            // После повторного входа ещё нет разрешения на изменение HTTPS.
            assert!(state.set(owner, &p, "ready").ssh_checked);
        }
        grants(&server, &p, 2).await;
        let (changed, another) = start(vec![key()], false).await;
        let result = super::super::vps_probe(
            app.state(),
            app.state(),
            owner.map(str::to_owned),
            changed,
            false,
            false,
            Some(p.id.clone()),
            None,
        )
        .await;
        assert_eq!(result.err().as_deref(), Some("host_changed"));
        assert_eq!(another.passwords.load(Ordering::SeqCst), 0);
        let status = super::super::vps_status(app.state(), app.state(), owner.map(str::to_owned))
            .await
            .unwrap()
            .unwrap();
        assert!(locked(&state.review).is_none());
        assert_eq!(status.actions, ["diagnose"]);
        assert!(!status.published && !status.ssh_checked && status.review_id.is_none());
        assert_eq!(status.problem.as_deref(), Some("host_changed"));
    }
}

#[tokio::test]
async fn vps_reinspection_requires_an_empty_target_and_fresh_consent_after_port_conflict() {
    use tauri::Manager;
    for (_, db) in mw_db::testing::all_backends().await {
        let (target, server) = start(vec![key(); 4], false).await;
        let proof = ssh::probe_host(target.clone()).await.unwrap();
        let mut p = Profile::new(proof, false, true).unwrap();
        p.phase = Phase::Preparing;
        let mut failure = super::install::examined();
        failure["ok"] = serde_json::json!(false);
        failure["error"] = serde_json::json!("port");
        failure["state"] = serde_json::json!("empty");
        failure["install_id"] = serde_json::json!("");
        failure["issue"] = serde_json::json!({"stage":"port","code":"occupied","resource":"https",
            "expected":"8443","actual":"18443","checked_at":100,"source":"server"});
        p.record_install_failure(&serde_json::from_value(failure).unwrap());
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        p.save(dir).unwrap();
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let net = Network::start(dir, dir, Some(core), crate::network::Settings::default()).await;
        let state = Arc::new(Controller::default());
        let app = tauri::test::mock_app();
        app.manage(net);
        app.manage(state.clone());
        let view = super::super::vps_status(app.state(), app.state(), None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(serde_json::to_value(view).unwrap()["can_reinspect"], true);
        let old = super::super::vps_resume(app.state(), app.state(), None, p.id.clone()).await;
        assert_eq!(old.err().as_deref(), Some("outdated"));
        assert!(locked(&state.progress).is_none());
        let probe = super::super::vps_probe(
            app.state(),
            app.state(),
            None,
            target,
            false,
            false,
            None,
            None,
        )
        .await
        .unwrap();
        let checked = serde_json::to_value(probe).unwrap();
        assert_eq!(checked["known"], true);
        assert_eq!(checked["operation_id"], p.id);
        let check = || {
            super::super::vps_check(
                app.state(),
                app.state(),
                None,
                p.id.clone(),
                super::super::Login::Password {
                    password: "valid-example".into(),
                },
                false,
                false,
                Some("example-sudo".into()),
                None,
                None,
            )
        };
        let mut value = super::install::examined();
        value["install_id"] = serde_json::json!(p.id);
        *server.start_status.lock().await = Some(serde_json::to_vec(&value).unwrap());
        let view = serde_json::to_value(check().await.unwrap()).unwrap();
        assert_eq!(view["problem"], "occupied");
        assert!(view["review_id"].is_null());
        value["state"] = serde_json::json!("empty");
        value["install_id"] = serde_json::json!("");
        value["tls_port"] = serde_json::json!(18443);
        *server.start_status.lock().await = Some(serde_json::to_vec(&value).unwrap());
        let view = serde_json::to_value(check().await.unwrap()).unwrap();
        assert_eq!(view["actions"], serde_json::json!(["install", "publish"]));
        assert_eq!(view["remembered"], false);
        assert_eq!(view["return_issue"], "needs_connection");
        assert!(
            state
                .draft
                .lock()
                .await
                .as_ref()
                .unwrap()
                .pending_login
                .is_none()
        );
        assert_eq!(view["inspection"]["https_port"], 18443);
        assert!(view["review_id"].is_string());
        assert_eq!(Profile::read(dir).unwrap().unwrap().tls_port, 8443);
        assert!(locked(&state.progress).is_none());
        assert_eq!(server.starts.lock().await.len(), 0);
    }
}

#[tokio::test]
async fn vps_reinspection_rechecks_current_staging_without_resetting_or_reinstalling() {
    use serde_json::json;
    use tauri::Manager;
    for (_, db) in mw_db::testing::all_backends().await {
        let (target, server) = start(vec![key(); 9], false).await;
        let proof = ssh::probe_host(target.clone()).await.unwrap();
        let mut p = Profile::new(proof, false, true).unwrap();
        p.phase = Phase::Preparing;
        let mut failure = super::install::examined();
        failure["ok"] = json!(false);
        failure["error"] = json!("docker");
        failure["state"] = json!("staging");
        failure["step"] = json!("prepare");
        failure["install_id"] = json!(p.id);
        failure["operation_id"] = json!(null);
        let mut approved = failure["inspection"].clone();
        approved["docker"] = json!("missing");
        approved["https_port"] = json!(8443);
        p.inspection = Some(Box::new(serde_json::from_value(approved).unwrap()));
        p.approve(true, None).unwrap();
        failure["issue"] = json!({"stage":"docker","code":"stopped","resource":"docker.service",
            "checked_at":100,"source":"server"});
        p.record_install_failure(&serde_json::from_value(failure.clone()).unwrap());
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        p.save(dir).unwrap();
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let net = Network::start(dir, dir, Some(core), crate::network::Settings::default()).await;
        let state = Arc::new(Controller::default());
        let app = tauri::test::mock_app();
        app.manage(net);
        app.manage(state.clone());
        let view = super::super::vps_status(app.state(), app.state(), None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(serde_json::to_value(view).unwrap()["can_reinspect"], false);
        super::super::vps_probe(
            app.state(),
            app.state(),
            None,
            target,
            false,
            false,
            Some(p.id.clone()),
            None,
        )
        .await
        .unwrap();
        let check = || {
            super::super::vps_check(
                app.state(),
                app.state(),
                None,
                p.id.clone(),
                super::super::Login::Password {
                    password: "valid-example".into(),
                },
                false,
                false,
                Some("example-sudo".into()),
                None,
                None,
            )
        };
        let mut wrong = failure.clone();
        wrong["state"] = json!("empty");
        wrong["ok"] = json!(true);
        wrong["install_id"] = json!("");
        *server.start_status.lock().await = Some(serde_json::to_vec(&wrong).unwrap());
        let view = serde_json::to_value(check().await.unwrap()).unwrap();
        assert_eq!(view["problem"], "wrong_server");
        *server.start_status.lock().await = Some(serde_json::to_vec(&failure).unwrap());
        let view = serde_json::to_value(check().await.unwrap()).unwrap();
        assert_eq!(view["problem"], "install_failed");
        assert!(view["status"].is_null() && view["review_id"].is_null());
        failure["issue"] = json!({"stage":"prepare","code":"docker","resource":"staging",
            "checked_at":100,"source":"server"});
        // В режиме SSH для продолжения обязателен только проверенный внутренний порт.
        for (field, other) in [
            ("http_port", json!(18080)),
            ("services_status", json!("unknown")),
        ] {
            let mut occupied = failure.clone();
            occupied["inspection"][field] = other;
            *server.start_status.lock().await = Some(serde_json::to_vec(&occupied).unwrap());
            let view = serde_json::to_value(check().await.unwrap()).unwrap();
            assert_eq!(view["problem"], "publish_failed");
            assert_eq!(view["issue"]["stage"], "port");
            assert_eq!(view["issue"]["resource"], "http");
            assert!(view["status"].is_null() && view["review_id"].is_null());
            assert!(Profile::read(dir).unwrap().unwrap().verify_staging());
        }
        // Пакеты уже проверены и сохранены нашей незавершённой установкой.
        failure["inspection"]["docker"] = json!("unknown");
        failure["inspection"]["docker_setup"] = json!("enable");
        *server.start_status.lock().await = Some(serde_json::to_vec(&failure).unwrap());
        let view = serde_json::to_value(check().await.unwrap()).unwrap();
        assert!(view["problem"].is_null() && view["review_id"].is_null());
        assert_eq!(view["status"]["stage"], "paused");
        assert!(view["status"]["issue"].is_null());
        assert_eq!(view["status"]["verify_staging"], false);
        assert_eq!(view["status"]["operation_id"], p.id);
        assert_eq!(view["actions"], json!([]));
        let saved = Profile::read(dir).unwrap().unwrap();
        assert_eq!(saved.attempt, p.attempt);
        assert_eq!(
            saved.continuation(&serde_json::from_value(failure).unwrap(), false),
            super::super::install::Continuation::ResumeNew
        );
        assert_eq!(server.starts.lock().await.len(), 0);
    }
}

#[tokio::test]
async fn vps_reinspection_activates_only_the_verified_held_transfer_after_port_conflict() {
    use serde_json::json;
    use tauri::Manager;
    for (_, db) in mw_db::testing::all_backends().await {
        let (target, server) = start(vec![key(); 12], false).await;
        let proof = ssh::probe_host(target.clone()).await.unwrap();
        let session = ssh::connect(&proof, &Credential::Password("valid-example".into()))
            .await
            .unwrap();
        let remote = Remote::new(Arc::new(session), Some("example-sudo".into()))
            .await
            .unwrap();
        let mut p = Profile::new(proof, true, false).unwrap();
        p.phase = Phase::Activating;
        let mut value = super::install::examined();
        value["state"] = json!("staging");
        value["step"] = json!("verify");
        value["install_id"] = json!(p.id);
        value["operation_id"] = json!(p.attempt);
        value["inspection"]["https_port"] = json!(8443);
        p.inspection = Some(Box::new(
            serde_json::from_value(value["inspection"].clone()).unwrap(),
        ));
        p.approve(false, None).unwrap();
        let mut failure = value.clone();
        failure["inspection"]["https_port"] = json!(18443);
        failure["ok"] = json!(false);
        failure["error"] = json!("port");
        failure["issue"] = json!({"stage":"port","code":"occupied","resource":"https",
            "source":"server","checked_at":100,"expected":"8443","actual":"18443"});
        p.record_install_failure(&serde_json::from_value(failure.clone()).unwrap());
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        let token = Some(
            core.login("admin", "тестовый-пароль", "перенос")
                .await
                .unwrap()
                .token,
        );
        let net = Network::start(dir, dir, Some(core), crate::network::Settings::default()).await;
        let state = Arc::new(Controller::default());
        *locked(&state.hold) = Some(net.reserve_vps(token.as_deref(), true).await.unwrap());
        net.route_vps(p.private_peer(&remote), true).await.unwrap();
        p.save(dir).unwrap();
        state.set(token.as_deref(), &p, "paused");
        let app = tauri::test::mock_app();
        app.manage(net.clone());
        app.manage(state.clone());
        let status = super::super::vps_status(app.state(), app.state(), token.clone())
            .await
            .unwrap()
            .unwrap();
        assert!(status.verify_staging && !status.can_reinspect);
        assert_eq!(serde_json::to_value(status).unwrap()["can_cancel"], false);
        assert_eq!(
            super::super::vps_cancel(app.state(), app.state(), token.clone(), p.id.clone())
                .await
                .err()
                .as_deref(),
            Some("archived")
        );
        let resume =
            || super::super::vps_resume(app.state(), app.state(), token.clone(), p.id.clone());
        assert_eq!(resume().await.err().as_deref(), Some("outdated"));
        let probe = |user| {
            super::super::vps_probe(
                app.state(),
                app.state(),
                user,
                target.clone(),
                true,
                false,
                Some(p.id.clone()),
                None,
            )
        };
        assert_eq!(
            probe(Some("другой".into())).await.err().as_deref(),
            Some("denied")
        );
        probe(token.clone()).await.unwrap();
        let check = || {
            super::super::vps_check(
                app.state(),
                app.state(),
                token.clone(),
                p.id.clone(),
                super::super::Login::Password {
                    password: "valid-example".into(),
                },
                false,
                false,
                Some("example-sudo".into()),
                None,
                None,
            )
        };
        for (field, wrong) in [
            ("operation_id", json!("1".repeat(32))),
            ("step", json!("cancelled")),
            ("install_id", json!("2".repeat(32))),
        ] {
            let mut other = value.clone();
            other[field] = wrong;
            *server.start_status.lock().await = Some(serde_json::to_vec(&other).unwrap());
            assert_eq!(
                serde_json::to_value(check().await.unwrap()).unwrap()["problem"],
                "wrong_server"
            );
            assert!(Profile::read(dir).unwrap().unwrap().verify_staging());
        }
        *server.start_status.lock().await = Some(serde_json::to_vec(&failure).unwrap());
        let view = serde_json::to_value(check().await.unwrap()).unwrap();
        assert_eq!(view["problem"], "publish_failed");
        assert_eq!(view["issue"]["code"], "occupied");
        assert_eq!(resume().await.err().as_deref(), Some("outdated"));
        *server.start_status.lock().await = Some(serde_json::to_vec(&value).unwrap());
        let checked = serde_json::to_value(check().await.unwrap()).unwrap();
        assert_eq!(checked["status"]["verify_staging"], false);
        assert_eq!(checked["status"]["can_cancel"], false);
        assert_eq!(checked["status"]["stage"], "paused");
        assert_eq!(checked["status"]["operation_id"], p.id);
        // Временный сбой проверки системных служб до activate тоже требует
        // нового осмотра с правами владельца и сохранением прежней попытки.
        let mut conflict = value.clone();
        conflict["ok"] = json!(false);
        conflict["error"] = json!("conflict");
        conflict["issue"] = json!({"stage":"inspect","code":"conflict","resource":"staging",
            "source":"server","checked_at":100});
        *server.start_status.lock().await = Some(serde_json::to_vec(&value).unwrap());
        *server.staging_inspection.lock().await = Some(serde_json::to_vec(&conflict).unwrap());
        resume().await.unwrap();
        drop(
            tokio::time::timeout(Duration::from_secs(5), state.task.lock())
                .await
                .unwrap(),
        );
        let stopped = Profile::read(dir).unwrap().unwrap();
        assert_eq!(stopped.attempt, p.attempt);
        assert!(stopped.verify_staging() && !stopped.can_cancel());
        assert_eq!(stopped.problem.as_deref(), Some("occupied"));
        assert_eq!(stopped.issue.unwrap().stage, "inspect");
        assert_eq!(resume().await.err().as_deref(), Some("outdated"));
        probe(token.clone()).await.unwrap();
        *server.start_status.lock().await = Some(serde_json::to_vec(&value).unwrap());
        let checked = serde_json::to_value(check().await.unwrap()).unwrap();
        assert_eq!(checked["status"]["verify_staging"], false);
        assert!(server.starts.lock().await.is_empty());
        *server.start_status.lock().await = Some(serde_json::to_vec(&value).unwrap());
        *server.staging_inspection.lock().await = Some(serde_json::to_vec(&value).unwrap());
        value["state"] = json!("active");
        value["step"] = json!("private_ready");
        *server.start_result.lock().await = Some(serde_json::to_vec(&value).unwrap());
        server.api.lock().await.push_back(server_info(&p.id));
        resume().await.unwrap();
        let _task = tokio::time::timeout(Duration::from_secs(5), state.task.lock())
            .await
            .unwrap();
        let saved = Profile::read(dir).unwrap().unwrap();
        assert_eq!(&*server.starts.lock().await, &["activate"]);
        assert_eq!(saved.phase, Phase::Active, "{:?}", saved.problem);
        assert_eq!(saved.attempt, p.attempt);
        assert_eq!(saved.id, p.id);
        assert!(locked(&state.hold).is_some());
        assert!(net.vps_core().unwrap().try_hold_api_access().is_err());
    }
}

#[tokio::test]
async fn vps_reinspection_after_restart_checks_the_port_and_the_activation_response() {
    use super::super::maintenance::resume_with;
    use serde_json::json;
    let (mut p, remote, server) = active_server().await;
    p.transfer = true;
    p.phase = Phase::Activating;
    let mut value = super::install::examined();
    value["state"] = json!("staging");
    value["step"] = json!("verify");
    value["operation_id"] = json!(p.attempt);
    value["inspection"]["https_port"] = json!(8443);
    p.inspection = Some(Box::new(
        serde_json::from_value(value["inspection"].clone()).unwrap(),
    ));
    p.approve(false, None).unwrap();
    let mut failed = value.clone();
    failed["ok"] = json!(false);
    failed["error"] = json!("docker");
    failed["issue"] = json!({"stage":"docker","code":"stopped","resource":"docker.service",
        "source":"server","checked_at":100});
    p.record_install_failure(&serde_json::from_value(failed).unwrap());
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let net = Network::start(dir, dir, None, crate::network::Settings::default()).await;
    p.save(dir).unwrap();
    net.route_vps(p.private_peer(&remote), true).await.unwrap();
    let mut occupied = value.clone();
    occupied["inspection"]["http_port"] = json!(18080);
    let mut active = value.clone();
    active["state"] = json!("active");
    active["step"] = json!("private_ready");
    let mut wrong = active.clone();
    wrong["operation_id"] = json!("3".repeat(32));
    let resume = || resume_with(&net, Some(remote.clone()));
    *server.start_status.lock().await = Some(serde_json::to_vec(&value).unwrap());
    *server.staging_inspection.lock().await = Some(serde_json::to_vec(&occupied).unwrap());
    *server.start_result.lock().await = Some(serde_json::to_vec(&wrong).unwrap());
    let messages = super::super::diagnostics::capture(async {
        assert_eq!(resume().await, Err("publish_failed".into()));
    })
    .await;
    assert!(
        messages
            .iter()
            .any(|(_, text)| text.contains("docker/stopped"))
    );
    assert!(
        messages
            .iter()
            .any(|(_, text)| text.contains("port/occupied"))
    );
    assert!(server.starts.lock().await.is_empty());
    let saved = Profile::read(dir).unwrap().unwrap();
    assert!(saved.verify_staging());
    assert_eq!(saved.attempt, p.attempt);
    assert_eq!(saved.issue.unwrap().stage, "port");
    *server.start_status.lock().await = Some(serde_json::to_vec(&value).unwrap());
    *server.staging_inspection.lock().await = Some(serde_json::to_vec(&value).unwrap());
    assert_eq!(resume().await, Err("wrong_server".into()));
    assert_eq!(
        Profile::read(dir).unwrap().unwrap().phase,
        Phase::Activating
    );
    *server.start_status.lock().await = Some(serde_json::to_vec(&value).unwrap());
    *server.staging_inspection.lock().await = Some(serde_json::to_vec(&value).unwrap());
    *server.start_result.lock().await = Some(serde_json::to_vec(&active).unwrap());
    server.api.lock().await.push_back(server_info(&p.id));
    resume().await.unwrap();
    let saved = Profile::read(dir).unwrap().unwrap();
    assert_eq!(saved.phase, Phase::Active);
    assert_eq!(saved.attempt, p.attempt);
    assert!(saved.issue.is_none() && saved.failure_target.is_none());
    assert_eq!(&*server.starts.lock().await, &["activate", "activate"]);
}

struct Setup {
    app: tauri::App<tauri::test::MockRuntime>,
    net: Arc<Network>,
    state: Arc<Controller>,
    server: Server,
    token: Option<String>,
    profile: Profile,
    reply: serde_json::Value,
    _temp: tempfile::TempDir,
}

impl Setup {
    async fn new(core: mw_core::Core, transfer: bool, phase: Phase) -> Self {
        use serde_json::json;
        use tauri::Manager;
        let token = if transfer {
            mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
                .await
                .unwrap();
            Some(
                core.login("admin", "тестовый-пароль", "перенос")
                    .await
                    .unwrap()
                    .token,
            )
        } else {
            None
        };
        let (target, server) = start(vec![key(); 12], false).await;
        let proof = ssh::probe_host(target).await.unwrap();
        let mut profile = Profile::new(proof, transfer, false).unwrap();
        profile.phase = phase;
        let mut reply = super::install::examined();
        reply["install_id"] = json!(profile.id);
        reply["state"] = json!("staging");
        reply["step"] = json!("verify");
        reply["operation_id"] = if transfer {
            json!(profile.attempt)
        } else {
            json!(null)
        };
        reply["inspection"]["https_port"] = json!(8443);
        profile.inspection = Some(Box::new(
            serde_json::from_value(reply["inspection"].clone()).unwrap(),
        ));
        profile.approve(false, None).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        profile.save(dir).unwrap();
        let net = Network::start(dir, dir, Some(core), crate::network::Settings::default()).await;
        let state = Arc::new(Controller::default());
        let app = tauri::test::mock_app();
        app.manage(net.clone());
        app.manage(state.clone());
        Self {
            app,
            net,
            state,
            server,
            token,
            profile,
            reply,
            _temp: temp,
        }
    }

    async fn probe(&self, edit: bool) -> Result<serde_json::Value, String> {
        use tauri::Manager;
        let response = super::super::vps_probe(
            self.app.state(),
            self.app.state(),
            self.token.clone(),
            self.profile.proof.target.clone(),
            self.profile.transfer,
            false,
            edit.then(|| self.profile.id.clone()),
            None,
        )
        .await?;
        Ok(serde_json::to_value(response).unwrap())
    }

    async fn check(&self) -> serde_json::Value {
        use tauri::Manager;
        *self.server.staging_inspection.lock().await =
            Some(serde_json::to_vec(&self.reply).unwrap());
        let response = super::super::vps_check(
            self.app.state(),
            self.app.state(),
            self.token.clone(),
            self.profile.id.clone(),
            super::super::Login::Password {
                password: "valid-example".into(),
            },
            false,
            false,
            Some("example-sudo".into()),
            None,
            None,
        )
        .await
        .unwrap();
        serde_json::to_value(response).unwrap()
    }

    async fn cancel(&self) {
        use tauri::Manager;
        assert!(
            super::super::vps_cancel(
                self.app.state(),
                self.app.state(),
                self.token.clone(),
                self.profile.id.clone()
            )
            .await
            .unwrap()
            .is_none()
        );
    }

    fn saved(&self) -> Profile {
        Profile::read(self.net.vps_dir()).unwrap().unwrap()
    }
}

#[tokio::test]
async fn vps_activating_without_route_refreshes_the_snapshot() {
    use tauri::Manager;
    for (_, db) in mw_db::testing::all_backends().await {
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let setup = Setup::new(core, true, Phase::Activating).await;
        setup.probe(true).await.unwrap();
        let view = setup.check().await;
        assert!(view["problem"].is_null());
        assert!(setup.net.vps_peer().await.is_none());
        let disk = crate::network::Settings::read(setup.net.vps_dir()).unwrap();
        assert!(
            serde_json::to_value(disk)
                .unwrap()
                .get("archived")
                .is_none()
        );
        assert_eq!(setup.saved().phase, Phase::Staging);
        assert_eq!(view["status"]["can_cancel"], true);

        let server = &setup.server;
        *server.start_status.lock().await = Some(serde_json::to_vec(&setup.reply).unwrap());
        *server.staging_inspection.lock().await = Some(serde_json::to_vec(&setup.reply).unwrap());
        let mut reset = setup.reply.clone();
        reset["step"] = serde_json::json!("database");
        *server.start_result.lock().await = Some(serde_json::to_vec(&reset).unwrap());
        super::super::vps_resume(
            setup.app.state(),
            setup.app.state(),
            setup.token.clone(),
            setup.profile.id.clone(),
        )
        .await
        .unwrap();
        let guard = tokio::time::timeout(Duration::from_secs(5), setup.state.task.lock())
            .await
            .unwrap();
        assert_eq!(&*server.starts.lock().await, &["reset"]);
        assert_eq!(setup.saved().problem.as_deref(), Some("wrong_server"));
        drop(guard);

        // Тот же сбой, но владелец сразу отменяет перенос без повторного входа.
        setup.profile.save(setup.net.vps_dir()).unwrap();
        setup.cancel().await;
        assert_eq!(setup.saved().phase, Phase::Pending);
    }
}

#[tokio::test]
async fn vps_cancelled_own_staging_can_be_continued() {
    use super::super::install::Continuation;
    use serde_json::json;
    for (transfer, active, expected) in [
        (true, false, Continuation::Refresh),
        (false, false, Continuation::ResumeNew),
        (false, true, Continuation::Connect),
    ] {
        for (_, db) in mw_db::testing::all_backends().await {
            let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
                .await
                .unwrap();
            let mut setup = Setup::new(core, transfer, Phase::Staging).await;
            setup.cancel().await;
            assert_eq!(setup.saved().phase, Phase::Pending);
            setup.probe(false).await.unwrap();
            if active {
                setup.reply["state"] = json!("active");
            }
            setup.reply["install_id"] = json!("e1".repeat(16));
            assert_eq!(setup.check().await["problem"], "occupied");
            assert_eq!(setup.saved().phase, Phase::Pending);
            setup.reply["install_id"] = json!(setup.profile.id);
            let report = setup.check().await;
            assert!(report["problem"].is_null(), "{report}");
            assert_eq!(report["status"]["stage"], "paused");
            assert!(report["status"]["problem"].is_null());
            assert!(report["review_id"].is_null());
            let saved = setup.saved();
            assert!(saved.approval.is_some());
            assert_eq!(saved.attempt, setup.profile.attempt);
            assert_eq!(
                saved.continuation(&serde_json::from_value(setup.reply).unwrap(), false),
                expected
            );
        }
    }
}

#[tokio::test]
async fn vps_transfer_is_not_blocked_by_a_cancelled_first_run_setup() {
    use tauri::Manager;
    for (_, db) in mw_db::testing::all_backends().await {
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let mut setup = Setup::new(core, false, Phase::Pending).await;
        let core = setup.net.vps_core().unwrap();
        mw_server::create_admin(core, "admin", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        let admin = mw_core::Actor::unrestricted("Тест");
        let role = core
            .create_role(
                &admin,
                mw_core::NewRole {
                    name: "Приём".into(),
                    permissions: mw_domain::permission::PermissionSet::empty(),
                },
            )
            .await
            .unwrap();
        core.create_user(
            &admin,
            mw_core::NewUser {
                login: "other".into(),
                display_name: "Приёмщик".into(),
                password: "тестовый-пароль".into(),
                can_sign_in: true,
                is_master: false,
                role_id: role.id,
            },
        )
        .await
        .unwrap();
        setup.profile.transfer = true;
        setup.token = Some(
            core.login("other", "тестовый-пароль", "проверка")
                .await
                .unwrap()
                .token,
        );
        assert_eq!(setup.probe(false).await.unwrap_err(), "denied");
        setup.token = Some(
            core.login("admin", "тестовый-пароль", "перенос")
                .await
                .unwrap()
                .token,
        );
        let probe = setup.probe(false).await.unwrap();
        assert_ne!(probe["operation_id"], setup.profile.id);
        assert_eq!(probe["known"], false);
        assert_eq!(setup.saved().id, setup.profile.id);
        let mut previous = setup.saved();
        assert!(!previous.transfer);
        previous.phase = Phase::Preparing;
        previous.save(setup.net.vps_dir()).unwrap();
        assert_eq!(setup.probe(false).await.unwrap_err(), "setup_superseded");
        let status =
            super::super::vps_status(setup.app.state(), setup.app.state(), setup.token.clone())
                .await
                .unwrap()
                .unwrap();
        assert_eq!(status.problem.as_deref(), Some("setup_superseded"));
        assert_eq!(status.stage, "paused");
        let resume = super::super::vps_resume(
            setup.app.state(),
            setup.app.state(),
            setup.token.clone(),
            setup.profile.id.clone(),
        )
        .await;
        assert_eq!(resume.err().as_deref(), Some("setup_superseded"));
        setup.cancel().await;
        assert_eq!(setup.saved().phase, Phase::Pending);
    }
}

#[tokio::test]
async fn vps_cancelled_setup_accepts_a_reinstalled_host_after_review() {
    for (_, db) in mw_db::testing::all_backends().await {
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let mut setup = Setup::new(core, true, Phase::Staging).await;
        let (target, another) = start(vec![key(); 3], false).await;
        setup.profile.remembered = true;
        setup.profile.save(setup.net.vps_dir()).unwrap();
        setup.profile.proof.target = target;
        assert_eq!(setup.probe(true).await.unwrap_err(), "host_changed");
        setup.cancel().await;
        let probe = setup.probe(false).await.unwrap();
        assert_ne!(probe["operation_id"], setup.profile.id);
        assert_eq!(probe["known"], false);
        assert_eq!(probe["remembered"], false);
        assert_eq!(
            probe["previous_fingerprint"],
            setup.profile.proof.fingerprint
        );
        assert_ne!(probe["fingerprint"], setup.profile.proof.fingerprint);
        assert_eq!(another.passwords.load(Ordering::SeqCst), 0);
        assert_eq!(setup.saved().id, setup.profile.id);
    }
}

#[tokio::test]
async fn replaced_setup_login_is_deleted_for_another_ip() {
    use keyring::{Entry, mock::MockCredential};
    for (_, db) in mw_db::testing::all_backends().await {
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let setup = Setup::new(core, false, Phase::Pending).await;
        let mut old = setup.saved();
        old.proof.target.ip = "192.0.2.1".parse().unwrap();
        old.remembered = true;
        old.save(setup.net.vps_dir()).unwrap();
        let entry = Arc::new(Entry::new_with_credential(Box::new(
            MockCredential::default(),
        )));
        let account = secrets::account(&old.id, &old.proof);
        secrets::TEST_ENTRY
            .scope((account, entry.clone()), async {
                secrets::save(
                    &old.id,
                    &old.proof,
                    &Credential::Password("valid-example".into()),
                    Some("example-sudo"),
                )
                .await
                .unwrap();
                setup.probe(false).await.unwrap();
                assert!(entry.get_secret().is_ok());
                setup
                    .state
                    .draft
                    .lock()
                    .await
                    .as_ref()
                    .unwrap()
                    .retire_previous()
                    .await;
                assert!(entry.get_secret().is_err());
            })
            .await;
    }
}

#[tokio::test]
async fn vps_saved_install_failure_allows_a_new_ssh_login() {
    use serde_json::json;
    for transfer in [true, false] {
        for (_, db) in mw_db::testing::all_backends().await {
            let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
                .await
                .unwrap();
            let phase = if transfer {
                Phase::Staging
            } else {
                Phase::Preparing
            };
            let mut setup = Setup::new(core, transfer, phase).await;
            setup.profile.problem = Some("needs_connection".into());
            setup.profile.save(setup.net.vps_dir()).unwrap();
            setup.reply["ok"] = json!(false);
            if transfer {
                setup.reply["step"] = json!("transfer");
                setup.reply["error"] = json!("transfer");
                setup.reply["issue"] = json!({"source":"server","stage":"transfer","code":"transfer","resource":"staging","checked_at":100});
            } else {
                setup.reply["state"] = json!("active");
                setup.reply["error"] = json!("restart");
            }
            setup.probe(true).await.unwrap();
            if transfer {
                setup.reply["saved_error"] = json!(false);
                assert_eq!(setup.check().await["problem"], "transfer_failed");
                assert!(locked(&setup.state.active).is_none());
            }
            setup.reply["saved_error"] = json!(true);
            let report = setup.check().await;
            assert!(report["problem"].is_null(), "{report}");
            assert_eq!(report["status"]["stage"], "paused");
            assert!(report["status"]["problem"].is_null());
            assert!(report["status"]["issue"].is_null());
            assert!(setup.saved().problem.is_none());
            assert!(locked(&setup.state.active).is_some());
        }
    }
}

#[tokio::test]
async fn vps_reinspection_rechecks_before_reset_and_never_renumbers_an_occupied_snapshot() {
    use serde_json::json;
    use tauri::Manager;
    for (_, db) in mw_db::testing::all_backends().await {
        let (mut p, remote, server) = active_server().await;
        p.transfer = true;
        p.phase = Phase::Staging;
        p.route = None;
        let mut value = super::install::examined();
        value["state"] = json!("staging");
        value["step"] = json!("verify");
        value["operation_id"] = json!(p.attempt);
        value["inspection"]["https_port"] = json!(8443);
        p.inspection = Some(Box::new(
            serde_json::from_value(value["inspection"].clone()).unwrap(),
        ));
        p.approve(false, None).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        let token = Some(
            core.login("admin", "тестовый-пароль", "перенос")
                .await
                .unwrap()
                .token,
        );
        let net = Network::start(dir, dir, Some(core), crate::network::Settings::default()).await;
        let state = Arc::new(Controller::default());
        p.save(dir).unwrap();
        *locked(&state.active) = Some(remote);
        let app = tauri::test::mock_app();
        app.manage(net.clone());
        app.manage(state.clone());
        *server.start_status.lock().await = Some(serde_json::to_vec(&value).unwrap());
        value["inspection"]["services"] = json!([{"port":8080,"name":"nginx"}]);
        *server.staging_inspection.lock().await = Some(serde_json::to_vec(&value).unwrap());
        value["ok"] = json!(false);
        value["error"] = json!("port");
        *server.start_result.lock().await = Some(serde_json::to_vec(&value).unwrap());
        super::super::vps_resume(app.state(), app.state(), token, p.id.clone())
            .await
            .unwrap();
        let _task = tokio::time::timeout(Duration::from_secs(5), state.task.lock())
            .await
            .unwrap();
        assert!(server.starts.lock().await.is_empty());
        let saved = Profile::read(dir).unwrap().unwrap();
        assert!(saved.verify_staging());
        assert_eq!(saved.attempt, p.attempt);
        assert!(net.vps_peer().await.is_none());
        assert_eq!(saved.issue.unwrap().stage, "port");
    }
}

#[tokio::test]
async fn interrupted_return_actually_recovers_to_the_same_journal_before_startup() {
    recover_cancelled_return(false).await;
}

#[cfg(unix)]
#[tokio::test]
async fn cancelled_return_never_follows_a_link() {
    recover_cancelled_return(true).await;
}

async fn recover_cancelled_return(link: bool) {
    use keyring::{Entry, mock::MockCredential};
    use serde_json::{Value, json};
    use std::fs;
    let (mut profile, _, server) = active_server().await;
    profile.remembered = true;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    profile.save(data).unwrap();
    let operation = "ad".repeat(16);
    let scope = format!("vps-{}-{}", profile.id, "de".repeat(16));
    let pending = json!({"installation":profile.id,"attempt":"cd".repeat(16),"confirming":false,
        "support_profile":scope,"support_id":operation});
    fs::write(data.join("vps-return.json"), pending.to_string()).unwrap();
    let copy = data.join(format!("vps-return-{}", "cd".repeat(16)));
    let other = data.join(format!("vps-return-{}", "ce".repeat(16)));
    fs::create_dir(&other).unwrap();
    fs::write(other.join("mywork.db"), b"other").unwrap();
    fs::write(data.join("mywork.db"), b"original").unwrap();
    if link {
        #[cfg(unix)]
        std::os::unix::fs::symlink(&other, &copy).unwrap();
    } else {
        fs::create_dir_all(copy.join("attachments")).unwrap();
        fs::write(copy.join("mywork.db"), b"partial").unwrap();
        fs::write(copy.join("attachments/1.jpg"), b"photo").unwrap();
    }
    *server.start_status.lock().await = Some(
        json!({"ok":true,"busy":false,"state":"active",
        "public":false,"free_bytes":100,"install_id":profile.id})
        .to_string()
        .into_bytes(),
    );
    let entry = Arc::new(Entry::new_with_credential(Box::new(
        MockCredential::default(),
    )));
    let account = secrets::account(&profile.id, &profile.proof);
    secrets::TEST_ENTRY
        .scope((account, entry), async {
            secrets::save(
                &profile.id,
                &profile.proof,
                &Credential::Password("valid-example".into()),
                Some("example-sudo"),
            )
            .await
            .unwrap();
            super::super::recover(data).await.unwrap();
        })
        .await;
    assert!(!data.join("vps-return.json").exists());
    assert!(!data.join("vps-local.json").exists());
    assert_eq!(copy.is_symlink(), link);
    assert_eq!(copy.exists(), link);
    assert_eq!(fs::read(data.join("mywork.db")).unwrap(), b"original");
    assert_eq!(fs::read(other.join("mywork.db")).unwrap(), b"other");
    assert_eq!(*server.starts.lock().await, ["cancel_export", "cleanup"]);
    let mut actions = Vec::new();
    for file in fs::read_dir(data.join("logs/support-desktop/commands")).unwrap() {
        let path = file.unwrap().path();
        if path.extension().unwrap() != "json" {
            continue;
        }
        let meta: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(meta["row"]["operation"], operation);
        assert_eq!(meta["row"]["profile"], scope);
        let action = meta["action"].as_str().unwrap();
        if action != "status" {
            assert!(meta["local_end"].is_string());
        }
        actions.push(action.to_owned());
    }
    actions.sort();
    assert_eq!(actions, ["cancel_export", "cleanup", "status"]);
}

#[tokio::test]
async fn returned_journal_contacts_only_a_verified_parent_with_unfinished_output() {
    check_returned_journal("13", 0, false, Some("confirmed")).await;
}

#[tokio::test]
async fn missing_remote_journal_is_closed_once() {
    check_returned_journal("14", 11, false, Some("Файла журнала на VPS нет")).await;
    check_returned_journal("14", 11, true, Some("Показана полученная часть")).await;
    check_returned_journal("14", 1, false, None).await;
    check_returned_journal("15", 11, false, None).await;
    check_returned_journal("16", 11, false, None).await;
}

async fn check_returned_journal(trace: &str, minutes: i64, partial: bool, expected: Option<&str>) {
    use keyring::{Entry, mock::MockCredential};
    use serde_json::json;
    use std::fs;
    let (mut profile, remote, server) = active_server().await;
    profile.remembered = true;
    profile.transfer = true;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    profile.save(data).unwrap();
    let attempt = "cd".repeat(16);
    let database = "de".repeat(16);
    let trace = trace.repeat(16);
    let returned = data.join(format!("vps-return-{attempt}"));
    fs::create_dir(&returned).unwrap();
    fs::write(returned.join("mywork.db"), []).unwrap();
    let files = data.join("logs/support-desktop/commands");
    fs::create_dir_all(&files).unwrap();
    let stamp = chrono::Utc::now().timestamp_millis() - minutes * 60_000;
    let body = files.join(format!("{trace}.jsonl"));
    if partial {
        fs::write(&body, b"{}\n").unwrap();
    }
    let meta = json!({
        "host":remote.journal_host(), "trace":trace,"action":"confirm_export",
        "row":{"profile":format!("vps-{}-{database}",profile.id),"native":true,"setup":null,
               "id":trace,"at":stamp,"section":"vps","message":"начало","failed":false,"operation":attempt}
    });
    fs::write(files.join(format!("{trace}.json")), meta.to_string()).unwrap();
    let entry = Arc::new(Entry::new_with_credential(Box::new(
        MockCredential::default(),
    )));
    let account = secrets::account(&profile.id, &profile.proof);
    secrets::TEST_ENTRY
        .scope((account, entry), async {
            secrets::save(
                &profile.id,
                &profile.proof,
                &Credential::Password("valid-example".into()),
                Some("example-sudo"),
            )
            .await
            .unwrap();
            let initial = server.passwords.load(Ordering::SeqCst);
            Controller::sync_returned(&returned, &database)
                .await
                .unwrap();
            fs::write(data.join("vps-local.json"), json!(attempt).to_string()).unwrap();
            Controller::sync_returned(&returned, &"55".repeat(16))
                .await
                .unwrap();
            assert_eq!(server.passwords.load(Ordering::SeqCst), initial);
            let result = tokio::time::timeout(
                Duration::from_secs(5),
                Controller::sync_returned(&returned, &database),
            )
            .await
            .unwrap();
            let meta: serde_json::Value =
                serde_json::from_slice(&fs::read(files.join(format!("{trace}.json"))).unwrap())
                    .unwrap();
            let Some(note) = expected else {
                assert!(result.is_err());
                assert!(meta["local_end"].is_null());
                return;
            };
            result.unwrap();
            if note == "confirmed" {
                assert!(fs::read_to_string(&body).unwrap().contains(note));
            } else {
                assert!(meta["local_end"].as_str().unwrap().contains(note));
                assert_eq!(
                    fs::read_to_string(&body).unwrap(),
                    if partial { "{}\n" } else { "" }
                );
            }
            Controller::sync_returned(&returned, &database)
                .await
                .unwrap();
            assert_eq!(server.passwords.load(Ordering::SeqCst), initial + 1);
            assert!(server.starts.lock().await.is_empty());
        })
        .await;
}

#[tokio::test]
async fn journal_read_resumes_the_same_ssh_stream_without_control_limit() {
    use std::io::{Read, Seek};
    let (_, remote, _) = active_server().await;
    let id = "12".repeat(16);
    let mut output = tempfile::tempfile().unwrap();
    assert!(remote.read_journal(&id, 0, &mut output).await.is_err());
    let received = output.stream_position().unwrap();
    assert_eq!(received, 2);
    assert!(
        remote
            .read_journal(&id, received, &mut output)
            .await
            .unwrap()
    );
    output.rewind().unwrap();
    let mut text = String::new();
    output.read_to_string(&mut text).unwrap();
    assert_eq!(text.len(), 3 + 65 * 32768 + 6);
    assert!(text.starts_with("xяa") && text.ends_with("afinal\n"));
}

#[tokio::test]
async fn journal_partial_ssh_output_survives_missing_exit_status() {
    let (_, remote, _) = active_server().await;
    let events = super::super::diagnostics::capture(async {
        assert!(
            remote
                .session
                .exec("journal-interrupted", &[])
                .await
                .is_err()
        );
    })
    .await;
    let text = events
        .iter()
        .map(|(_, s)| s.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    for item in ["часть ответа", "ошибка службы", "код выхода"] {
        assert!(text.contains(item), "{text}");
    }
}

#[tokio::test]
async fn journal_inline_inspection_emits_step_before_ssh_exit() {
    let (_, remote, _) = active_server().await;
    let events = super::super::diagnostics::capture(async {
        let response = remote.session.exec("journal-inspect", &[]).await.unwrap();
        assert_eq!(response.stdout, b"control");
        assert_eq!(response.stderr, b"warning\n");
    })
    .await;
    assert!(
        events
            .iter()
            .any(|(_, s)| s.contains("ufw status") && s.contains("код выхода 0"))
    );
}

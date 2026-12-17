#![allow(clippy::unwrap_used)]

use super::super::{
    agent,
    keys::{self, Credential},
    secrets,
    ssh::{self, SshTarget},
};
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

#[derive(Clone, Default)]
struct Server {
    passwords: Arc<AtomicUsize>,
    channels: Arc<Mutex<std::collections::HashMap<ChannelId, Channel<server::Msg>>>>,
    sftp: Files,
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
            reply.accept().await;
            tokio::spawn(async move {
                let mut stream = channel.into_stream();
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
        assert_eq!(command, b"test-sudo");
        session.channel_success(id)?;
        let channel = self.channels.lock().await.remove(&id).unwrap();
        let handle = session.handle();
        tokio::spawn(async move {
            let mut input = vec![];
            channel.into_stream().read_to_end(&mut input).await.unwrap();
            handle.data(id, input).await.unwrap();
            handle.extended_data(id, 1, "denied").await.unwrap();
            handle.exit_status_request(id, 1).await.unwrap();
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
        session.channel_success(id)?;
        let channel = self.channels.lock().await.remove(&id).unwrap();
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
async fn sftp_creates_private_files_and_directories() {
    let (target, server) = start(vec![key(); 2], false).await;
    let proof = ssh::probe_host(target).await.unwrap();
    let session = ssh::connect(&proof, &Credential::Password("valid-example".into()))
        .await
        .unwrap();
    session.check_sftp().await.unwrap();
    session.mkdir(".mw-example").await.unwrap();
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
    let encoded = secrets::encode(&credential).await.unwrap();
    assert!(!encoded.contains("example-phrase"));
    assert!(!encoded.contains("PRIVATE KEY"));
    let loaded = secrets::decode(&encoded).await.unwrap();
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
    let encoded = secrets::encode(&chosen).await.unwrap();
    let loaded = secrets::decode(&encoded)
        .await
        .unwrap()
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
    let value = secrets::encode(&Credential::Password("valid-example".into()))
        .await
        .unwrap();
    store.insert(name.clone(), value);
    let saved = secrets::decode(&store[&name]).await.unwrap();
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
    let value = secrets::encode(&credential).await.unwrap();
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

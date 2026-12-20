//! Подставная SFTP-служба. Все операции ограничены временной папкой теста.
use super::*;
use russh_sftp::protocol::{File, Name};
use serde_json::json;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Clone)]
pub(super) struct Tree {
    pub(super) home: Arc<tempfile::TempDir>,
    pub(super) commands: Arc<Mutex<Vec<(String, String)>>>,
    pub(super) fail_cleanup: Arc<AtomicBool>,
    pub(super) disconnect_read: Arc<AtomicBool>,
    pub(super) renames: Arc<AtomicUsize>,
    handle: Option<server::Handle>,
    listed: bool,
}

impl Tree {
    pub(super) async fn serve(server: &Server) -> Self {
        let tree = Self {
            home: Arc::new(tempfile::tempdir().unwrap()),
            commands: Default::default(),
            fail_cleanup: Default::default(),
            disconnect_read: Default::default(),
            renames: Default::default(),
            handle: None,
            listed: false,
        };
        *server.tree.lock().await = Some(tree.clone());
        tree
    }

    pub(super) fn session(mut self, handle: server::Handle) -> Self {
        self.handle = Some(handle);
        self
    }

    fn path(&self, name: &[u8]) -> Result<PathBuf, StatusCode> {
        let name = std::str::from_utf8(name).map_err(|_| StatusCode::PermissionDenied)?;
        let mut path = self.home.path().to_owned();
        if name.is_empty() || name.contains('\\') {
            return Err(StatusCode::PermissionDenied);
        }
        for part in Path::new(name).components() {
            let Component::Normal(part) = part else {
                return Err(StatusCode::PermissionDenied);
            };
            path.push(part);
            if path.is_symlink() {
                return Err(StatusCode::PermissionDenied);
            }
        }
        Ok(path)
    }

    pub(super) async fn script(&self, cmd: &[u8]) -> Vec<u8> {
        let mut args = std::str::from_utf8(cmd).unwrap().split_whitespace().rev();
        let step = args.next().unwrap();
        let folder = args.next().unwrap().strip_suffix("/vps.py").unwrap();
        let attempt = folder.strip_prefix(".mw-").unwrap();
        let path = self.path(folder.as_bytes()).unwrap();
        assert!(path.join("vps.py").is_file());
        self.commands
            .lock()
            .await
            .push((attempt.into(), step.into()));
        let mut reply = json!({"ok":true,"install_id":"aa".repeat(16),"state":"active","busy":false,
                        "public":false,"free_bytes":3000});
        match step {
            "export_backup" => {
                let archive = b"example";
                fs::write(path.join("backup.tar"), archive).unwrap();
                reply["size"] = json!(archive.len());
                reply["sha256"] =
                    json!(hex::encode(<sha2::Sha256 as sha2::Digest>::digest(archive)));
            }
            "upgrade" => {
                assert_eq!(fs::read(path.join("image.tar.gz")).unwrap(), b"image");
                reply["ok"] = json!(false);
                reply["error"] = json!("package");
            }
            "cleanup" if self.fail_cleanup.load(Ordering::SeqCst) => {
                reply["ok"] = json!(false);
                reply["error"] = json!("identity");
            }
            "cleanup" => {
                for name in ["backup.tar", "image.tar.gz"] {
                    let path = path.join(name);
                    if path.exists() {
                        fs::remove_file(path).unwrap();
                    }
                }
            }
            "restart" => {}
            _ => panic!("Неизвестная команда"),
        }
        serde_json::to_vec(&reply).unwrap()
    }

    fn attrs(&self, id: u32, name: &[u8]) -> Result<Attrs, StatusCode> {
        let meta = fs::symlink_metadata(self.path(name)?).map_err(|_| StatusCode::NoSuchFile)?;
        Ok(Attrs {
            id,
            attrs: (&meta).into(),
        })
    }
}

impl russh_sftp::server::Handler for Tree {
    type Error = StatusCode;
    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn mkdir(
        &mut self,
        id: u32,
        name: SftpString,
        _: FileAttributes,
    ) -> Result<Status, StatusCode> {
        fs::create_dir(self.path(name.as_bytes())?).map_err(|_| StatusCode::Failure)?;
        Ok(ok(id))
    }

    async fn open(
        &mut self,
        id: u32,
        name: SftpString,
        flags: OpenFlags,
        _: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        let path = self.path(name.as_bytes())?;
        if flags.contains(OpenFlags::READ) {
            if !path.is_file() {
                return Err(StatusCode::NoSuchFile);
            }
        } else {
            assert!(flags.contains(OpenFlags::CREATE | OpenFlags::WRITE | OpenFlags::EXCLUDE));
            fs::File::create_new(path).map_err(|_| StatusCode::Failure)?;
        }
        Ok(Handle {
            id,
            handle: name.into(),
        })
    }

    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
        Ok(ok(id))
    }

    async fn write(
        &mut self,
        id: u32,
        name: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusCode> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .open(self.path(name.as_ref())?)
            .unwrap();
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.write_all(&data).unwrap();
        Ok(ok(id))
    }

    async fn read(
        &mut self,
        id: u32,
        name: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusCode> {
        if self.disconnect_read.swap(false, Ordering::SeqCst) {
            self.handle
                .as_ref()
                .unwrap()
                .disconnect(russh::Disconnect::ByApplication, "test".into(), "en".into())
                .await
                .unwrap();
            return Err(StatusCode::Failure);
        }
        let mut file = fs::File::open(self.path(name.as_ref())?).unwrap();
        file.seek(SeekFrom::Start(offset)).unwrap();
        let mut buf = vec![0; len as usize];
        let count = file.read(&mut buf).unwrap();
        if count == 0 {
            return Err(StatusCode::Eof);
        }
        buf.truncate(count);
        Ok(Data { id, data: buf })
    }

    async fn lstat(&mut self, id: u32, name: SftpString) -> Result<Attrs, StatusCode> {
        self.attrs(id, name.as_bytes())
    }

    async fn fstat(&mut self, id: u32, name: SftpHandle) -> Result<Attrs, StatusCode> {
        self.attrs(id, name.as_ref())
    }

    async fn opendir(&mut self, id: u32, name: SftpString) -> Result<Handle, StatusCode> {
        if !self.path(name.as_bytes())?.is_dir() {
            return Err(StatusCode::NoSuchFile);
        }
        self.listed = false;
        Ok(Handle {
            id,
            handle: name.into(),
        })
    }

    async fn readdir(&mut self, id: u32, name: SftpHandle) -> Result<Name, StatusCode> {
        if self.listed {
            return Err(StatusCode::Eof);
        }
        self.listed = true;
        let files = fs::read_dir(self.path(name.as_ref())?)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                let meta = entry.metadata().unwrap();
                File {
                    filename: entry.file_name().into_string().unwrap(),
                    longname: String::new(),
                    attrs: (&meta).into(),
                }
            })
            .collect();
        Ok(Name { id, files })
    }

    async fn remove(&mut self, id: u32, name: SftpString) -> Result<Status, StatusCode> {
        fs::remove_file(self.path(name.as_bytes())?).map_err(|_| StatusCode::Failure)?;
        Ok(ok(id))
    }

    async fn rmdir(&mut self, id: u32, name: SftpString) -> Result<Status, StatusCode> {
        fs::remove_dir(self.path(name.as_bytes())?).map_err(|_| StatusCode::Failure)?;
        Ok(ok(id))
    }

    async fn rename(
        &mut self,
        id: u32,
        old: SftpString,
        new: SftpString,
    ) -> Result<Status, StatusCode> {
        self.renames.fetch_add(1, Ordering::SeqCst);
        fs::rename(self.path(old.as_bytes())?, self.path(new.as_bytes())?)
            .map_err(|_| StatusCode::Failure)?;
        Ok(ok(id))
    }
}

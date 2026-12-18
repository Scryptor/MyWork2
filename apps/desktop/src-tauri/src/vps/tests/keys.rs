#![allow(clippy::unwrap_used)]

use super::super::{keys, secrets};

#[tokio::test]
async fn revocation_requires_an_independent_login() {
    let proof = super::super::ssh::HostProof {
        target: super::super::ssh::SshTarget {
            ip: std::net::Ipv4Addr::LOCALHOST,
            port: 0,
            login: "example".into(),
        },
        fingerprint: "SHA256:example".into(),
    };
    let key = keys::Credential::ManagedKey(keys::generate().unwrap().to_string());
    assert!(
        keys::revoke("example", &proof, &key)
            .await
            .unwrap_err()
            .contains("другой способ")
    );
}

#[tokio::test]
async fn saved_login_uses_the_existing_password_unless_sudo_has_a_separate_one() {
    let original = r#"{"Password":"demo-login"}"#;
    let prior = secrets::decode(original, None).await.unwrap();
    assert_eq!(prior.sudo_password().as_deref(), Some("demo-login"));
    let value = secrets::encode(&prior.ssh, Some("demo-sudo"))
        .await
        .unwrap();
    let paired = secrets::decode(&value, None).await.unwrap();
    assert_eq!(paired.sudo_password().as_deref(), Some("demo-sudo"));
    let replaced = secrets::encode(&paired.ssh, None).await.unwrap();
    assert_eq!(replaced.as_str(), original);
    let prior_key = secrets::decode(r#"{"Agent":{"fingerprint":"SHA256:example"}}"#, None)
        .await
        .unwrap();
    assert!(prior_key.sudo_password().is_none());
}

#[tokio::test]
async fn enrollment_is_opt_in() {
    let password = keys::Credential::Password("example".into());
    let saved = secrets::encode(&password, None).await.unwrap();
    let loaded = secrets::decode(&saved, None).await.unwrap().ssh;
    assert!(matches!(loaded, keys::Credential::Password(_)));
    assert!(!saved.contains("PRIVATE KEY"));
}

#[cfg(unix)]
mod remote {
    use super::*;
    use std::{
        io::Write,
        os::unix::fs::PermissionsExt,
        path::Path,
        process::{Command, Stdio},
    };

    fn edit(home: &Path, line: &str, action: &str) -> bool {
        let mut command = Command::new("sh")
            .arg("-c")
            .arg(keys::EDIT_KEYS)
            .env("HOME", home)
            .current_dir(home)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        writeln!(command.stdin.take().unwrap(), "{action} {line}").unwrap();
        command.wait().unwrap().success()
    }

    fn home() -> (tempfile::TempDir, std::path::PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join(".ssh");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        (temp, dir.join("authorized_keys"))
    }

    fn line() -> String {
        keys::public_line(&keys::generate().unwrap()).unwrap()
    }

    #[test]
    fn repeated_enrollment_keeps_other_keys() {
        let (temp, path) = home();
        let key = line();
        let initial = format!("# first\nrestrict {}\n", line());
        std::fs::write(&path, &initial).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(edit(temp.path(), &key, "add"));
        assert!(edit(temp.path(), &key, "add"));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            format!("{initial}{key}\n")
        );
        assert!(edit(temp.path(), &key, "remove"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), initial);
    }

    #[test]
    fn failure_keeps_previous_method() {
        let (temp, path) = home();
        let key = line();
        let initial = format!("command=\"other program\",restrict {key}\n");
        std::fs::write(&path, &initial).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(!edit(temp.path(), &key, "add"));
        assert!(!edit(temp.path(), &key, "remove"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), initial);
    }

    #[test]
    fn symlink_is_left_untouched() {
        let (temp, path) = home();
        let other = temp.path().join("other");
        std::fs::write(&other, "initial").unwrap();
        std::os::unix::fs::symlink(&other, &path).unwrap();
        assert!(!edit(temp.path(), &line(), "add"));
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "initial");
    }
}

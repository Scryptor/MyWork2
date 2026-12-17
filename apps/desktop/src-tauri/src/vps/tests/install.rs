#![allow(clippy::unwrap_used)]
use super::super::remote::*;
use super::super::*;
use serde_json::json;

fn data() -> serde_json::Value {
    json!({"ok":true,"install_id":"aa".repeat(16),"operation_id":"bb".repeat(16),"state":"staging",
        "report":{"orders":5,"clients":2,"rows":18,"attachments":4,"files":4,"bytes":4096},"free_bytes":3000,"public":false,"busy":false})
}

#[test]
fn transfer_compares_all_counts_and_rejects_late_reports() {
    let original = data();
    let expected = serde_json::from_value(original["report"].clone()).unwrap();
    let good: Reply = serde_json::from_value(original.clone()).unwrap();
    let id = "aa".repeat(16);
    let operation = "bb".repeat(16);
    assert!(good.check_transfer(&id, &operation, &expected).is_ok());
    assert!(good.check_transfer(&id, &id, &expected).is_err());
    assert!(
        good.check_transfer(&operation, &operation, &expected)
            .is_err()
    );
    for name in ["orders", "clients", "bytes", "rows", "files", "attachments"] {
        let mut bad = original.clone();
        bad["report"][name] = json!(0);
        let reply: Reply = serde_json::from_value(bad).unwrap();
        assert!(reply.check_transfer(&id, &operation, &expected).is_err());
    }
}

#[test]
fn only_known_steps_can_run_outside_the_private_directory() {
    assert!(directory("not an id").is_err());
    assert!(directory("../.ssh").is_err());
    assert!(directory(&"ab".repeat(16)).is_ok());
    assert_eq!(error_code("disk"), "no_space");
    assert_eq!(error_code("uncertain"), "check_failed");
    assert_eq!(error_code("private client data"), "install_failed");
}

#[test]
fn no_password_or_path_in_persistent_state_and_no_silent_fallback() {
    let folder = tempfile::tempdir().unwrap();
    let proof = ssh::HostProof {
        target: ssh::SshTarget {
            ip: "192.0.2.44".parse().unwrap(),
            port: 2222,
            login: "tester".into(),
        },
        fingerprint: "SHA256:expected".into(),
    };
    let mut profile = Profile::new(proof, true, true).unwrap();
    assert!(valid_id(&profile.id));
    profile.phase = Phase::Activating;
    profile.save(folder.path()).unwrap();
    let saved = Profile::read(folder.path()).unwrap().unwrap();
    assert_eq!(saved.phase, Phase::Activating);
    assert!(!saved.can_cancel());
    let json = std::fs::read_to_string(folder.path().join(PROFILE)).unwrap();
    for field in ["password", "passphrase", "token", "key_path", "secret"] {
        assert!(!json.contains(field));
    }
    std::fs::write(folder.path().join(PROFILE), b"{}").unwrap();
    assert!(Profile::read(folder.path()).is_err());
}

#[test]
fn verify_download_before_offering_backup_or_certificate() {
    use super::super::maintenance::*;
    let root = b"synthetic-root";
    assert!(check_certificate(&identity::pem(root), root).is_ok());
    assert!(check_certificate(&identity::pem(b"wrong"), root).is_err());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("archive");
    std::fs::write(&file, b"test").unwrap();
    let digest = hex::encode(Sha256::digest(b"test"));
    assert!(verify_archive(&file, 4, &digest).is_ok());
    assert!(verify_archive(&file, 3, &digest).is_err());
    std::fs::write(&file, b"BAD!").unwrap();
    assert!(verify_archive(&file, 4, &digest).is_err());
}

#[test]
fn update_offered_only_when_client_is_newer() {
    assert_eq!(
        super::super::maintenance::update("0.1.2", "0.1.3"),
        Some("0.1.3".into())
    );
    assert_eq!(super::super::maintenance::update("0.1.3", "0.1.3"), None);
    assert_eq!(super::super::maintenance::update("0.1.10", "0.1.3"), None);
}

#[test]
fn retry_does_not_activate_a_different_copy_after_local_work_resumes() {
    use super::super::install::Continuation;
    let proof = ssh::HostProof {
        target: ssh::SshTarget {
            ip: "192.0.2.44".parse().unwrap(),
            port: 2222,
            login: "tester".into(),
        },
        fingerprint: "SHA256:expected".into(),
    };
    let mut profile = Profile::new(proof, true, true).unwrap();
    profile.id = "aa".repeat(16);
    profile.attempt = "bb".repeat(16);
    let mut remote: Reply = serde_json::from_value(data()).unwrap();
    profile.phase = Phase::Activating;
    assert_eq!(profile.continuation(&remote, true), Continuation::Activate);
    assert_eq!(profile.continuation(&remote, false), Continuation::Refresh);
    remote.operation_id = Some("ab".repeat(16));
    assert_eq!(profile.continuation(&remote, true), Continuation::Stop);
    remote.state = "active".into();
    assert_eq!(profile.continuation(&remote, true), Continuation::Stop);
    remote.operation_id = Some(profile.attempt.clone());
    assert_eq!(profile.continuation(&remote, true), Continuation::Connect);
    profile.phase = Phase::Staging;
    assert_eq!(profile.continuation(&remote, false), Continuation::Stop);
}

#[test]
fn expired_or_lost_root_is_never_replaced_on_an_existing_server() {
    let proof = ssh::HostProof {
        target: ssh::SshTarget {
            ip: "192.0.2.44".parse().unwrap(),
            port: 2222,
            login: "tester".into(),
        },
        fingerprint: "SHA256:expected".into(),
    };
    let mut p = Profile::new(proof, true, true).unwrap();
    assert!(!p.renewal_due(100));
    p.published = true;
    p.phase = Phase::Active;
    p.expires = Some(100 + 86400 * 31);
    assert!(!p.renewal_due(100));
    p.root = Some(vec![0, 1, 2]);
    assert!(p.renewal_due(100 + 86400));
    p.root = None;
    assert!(!p.renewal_due(100 + 86400 * 32));
}

#[tokio::test]
async fn warm_upload_is_matched_by_content_not_by_name_or_size() {
    let source = tempfile::tempdir().unwrap();
    let file = source.path().join("photo.jpg");
    std::fs::write(&file, b"snapshot1").unwrap();
    let first = content_name(&file).await.unwrap();
    std::fs::write(&file, b"snapshot2").unwrap();
    assert_ne!(first, content_name(&file).await.unwrap());
    assert_eq!(first, hex::encode(Sha256::digest(b"snapshot1")));
}

#[test]
fn only_the_owner_of_a_matching_public_profile_may_reconnect() {
    let dir = tempfile::tempdir().unwrap();
    let proof = ssh::HostProof {
        target: ssh::SshTarget {
            ip: "192.0.2.44".parse().unwrap(),
            port: 2222,
            login: "tester".into(),
        },
        fingerprint: "SHA256:expected".into(),
    };
    let mut profile = Profile::new(proof, true, true).unwrap();
    profile.published = true;
    profile.root = Some(vec![11; 512]);
    profile.phase = Phase::Active;
    let mut peer = profile.public_peer().unwrap();
    assert!(!owner(dir.path(), &peer));
    profile.save(dir.path()).unwrap();
    assert!(owner(dir.path(), &peer));
    peer.pin = "AA".repeat(32);
    assert!(!owner(dir.path(), &peer));
    peer = profile.public_peer().unwrap();
    peer.address = "192.0.2.45:8443".into();
    assert!(!owner(dir.path(), &peer));
    peer = profile.public_peer().unwrap();
    profile.id = new_id().unwrap();
    profile.save(dir.path()).unwrap();
    assert!(!owner(dir.path(), &peer));
    assert!(crate::network::identity_error(
        "Укажите адрес и порт мастерской, например 192.168.1.10:8443"
    ));
    assert!(!crate::network::identity_error("retry"));
}

#[test]
fn losing_network_settings_cannot_reopen_an_archived_local_database() {
    let dir = tempfile::tempdir().unwrap();
    let proof = ssh::HostProof {
        target: ssh::SshTarget {
            ip: "192.0.2.44".parse().unwrap(),
            port: 2222,
            login: "tester".into(),
        },
        fingerprint: "SHA256:expected".into(),
    };
    let mut profile = Profile::new(proof, true, true).unwrap();
    profile.phase = Phase::Staging;
    profile.save(dir.path()).unwrap();
    assert!(crate::network::Settings::read(dir.path()).is_ok());
    profile.phase = Phase::Active;
    profile.save(dir.path()).unwrap();
    assert!(crate::network::Settings::read(dir.path()).is_err());
    profile.transfer = false;
    profile.save(dir.path()).unwrap();
    assert!(crate::network::Settings::read(dir.path()).is_ok());
    assert!(!local_setup_allowed(dir.path(), &profile.id).unwrap());
    assert!(local_setup_allowed(dir.path(), &new_id().unwrap()).unwrap());
}

#[test]
fn the_first_failed_inspection_is_visible_and_reconnect_preserves_the_attempt() {
    let proof = ssh::HostProof {
        target: ssh::SshTarget {
            ip: "192.0.2.44".parse().unwrap(),
            port: 2222,
            login: "tester".into(),
        },
        fingerprint: "SHA256:expected".into(),
    };
    let mut profile = Profile::new(proof, false, true).unwrap();
    let attempt = profile.attempt.clone();
    assert!(!profile.editing(Some(&profile.id)));
    profile.begin();
    assert_eq!(profile.phase, Phase::Preparing);
    assert!(profile.editing(Some(&profile.id)));
    assert!(!profile.editing(None));
    assert!(!profile.editing(Some(&new_id().unwrap())));
    profile.phase = Phase::Activating;
    profile.begin();
    assert_eq!(profile.phase, Phase::Activating);
    assert_eq!(profile.attempt, attempt);
}

#[tokio::test]
async fn transfer_and_publish_have_distinct_results() {
    let old: Reply = serde_json::from_value(data()).unwrap();
    assert!(old.steps.is_empty());
    let mut response = data();
    response["ok"] = json!(false);
    response["error"] = json!("proxy");
    response["steps"] = json!([
        {"message":"nginx -t · код выхода 0","failed":false,"ms":10},
        {"message":"HTTPS 127.0.0.1:8443 · TCP · timeout","failed":true,"ms":5001}
    ]);
    let reply: Reply = serde_json::from_value(response).unwrap();
    let events = diagnostics::capture(async {
        diagnostics::activated(true);
        reply.record("publish");
    })
    .await;
    assert!(!events[0].0 && events[0].1.contains("Перенос"));
    assert!(!events[1].0 && events[1].1.contains("nginx -t"));
    assert!(events[2].0 && events[2].1.contains("TCP") && events[2].1.contains("5001"));
    assert_eq!(reply.success().err().unwrap(), "publish_failed");
}

#[tokio::test]
async fn connection_errors_keep_stage_and_os_cause() {
    let events = diagnostics::capture(async {
        for step in ["SSH", "SFTP", "HTTPS с рабочего места"] {
            diagnostics::failure(step, &std::io::Error::from_raw_os_error(13));
        }
    })
    .await;
    for ((failed, text), stage) in events.iter().zip(["SSH", "SFTP", "HTTPS с рабочего места"])
    {
        assert!(*failed && text.contains(stage) && text.contains("13"));
    }
    assert_eq!(events.len(), 3);
}

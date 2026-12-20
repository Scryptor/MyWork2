#![allow(clippy::unwrap_used)]
use super::super::remote::*;
use super::super::*;
use serde_json::json;

fn data() -> serde_json::Value {
    json!({"ok":true,"install_id":"aa".repeat(16),"operation_id":"bb".repeat(16),"state":"staging",
        "report":{"orders":5,"clients":2,"rows":18,"attachments":4,"files":4,"bytes":4096},"free_bytes":3000,"public":false,"busy":false})
}

fn active() -> Profile {
    let mut profile = Profile::new(
        ssh::HostProof {
            target: ssh::SshTarget {
                ip: "192.0.2.44".parse().unwrap(),
                port: 2222,
                login: "owner".into(),
            },
            fingerprint: "SHA256:expected".into(),
        },
        true,
        true,
    )
    .unwrap();
    profile.id = "aa".repeat(16);
    profile.phase = Phase::Active;
    profile.version = Some("0.2.2".into());
    profile
}

pub(super) fn examined() -> serde_json::Value {
    json!({
        "ok":true,"install_id":"aa".repeat(16),"operation_id":"bb".repeat(16),"state":"active",
        "free_bytes":3000,"public":false,"busy":false,"version":"0.2.2","api_port":8080,"tls_port":8443,
        "inspection":{"version":1,"checked_at":77,"docker":"compatible","engine_version":"28.3.0","compose_version":"2.38",
            "running":5,"stopped":1,"services":[{"port":443,"name":"caddy"}],"services_status":"checked",
            "addresses":[{"address":"10.0.0.2","network":"10.0.0.0/24"}],"addresses_known":true,
            "http_port":8080,"https_port":18443,"proxy":"none","ufw":"active"},
        "https":{"proxy":"none","status":"off","local":"unchecked","rule":"unknown","revision":"22".repeat(32),
            "rollback":"none","backup_ready":false}
    })
}

pub(super) fn pending() -> serde_json::Value {
    let mut value = examined();
    value["public"] = json!(true);
    value["tls_port"] = json!(18443);
    value["inspection"]["proxy"] = json!("container");
    value["https"] = json!({"proxy":"container","status":"pending","local":"ok","rule":"available",
        "revision":"33".repeat(32),"publication_id":"cd".repeat(16),"ip":"192.0.2.44","bind":"10.0.0.2",
        "source":"10.0.0.0/24","https_port":18443,"ca_sha256":hex::encode(Sha256::digest(b"root")),
        "rollback":"none","backup_ready":false});
    value
}

#[tokio::test]
async fn vps_owner_can_return_to_active_private_workshop_after_leaving() {
    use tauri::Manager;
    for (_, db) in mw_db::testing::all_backends().await {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let net = Network::start(data, data, Some(core), crate::network::Settings::default()).await;
        let app = tauri::test::mock_app();
        app.manage(net.clone());
        let state = Controller::default();
        let path = data.join("network.json");
        assert_eq!(state.reopen(&net).await, Err("denied".into()));
        let mut p = active();
        for (phase, transfer) in [
            (Phase::Pending, false),
            (Phase::Staging, false),
            (Phase::Active, true),
        ] {
            p.phase = phase;
            p.transfer = transfer;
            p.save(data).unwrap();
            let status = crate::network::network_status(app.state()).await.unwrap();
            assert!(serde_json::to_value(status).unwrap()["saved_vps"].is_null());
            assert_eq!(state.reopen(&net).await, Err("denied".into()));
            assert!(!path.exists());
        }
        p.transfer = false;
        p.route = Some(Route::Ssh);
        p.api_port = 18088;
        p.save(data).unwrap();
        let status = crate::network::network_status(app.state()).await.unwrap();
        assert_eq!(
            serde_json::to_value(status).unwrap()["saved_vps"],
            "192.0.2.44"
        );
        state.reopen(&net).await.unwrap();
        let settings = crate::network::Settings::read(data).unwrap();
        let peer = settings.peer.as_ref().unwrap();
        assert!(owner(data, peer));
        let Some(Transport::Private { install_id, tunnel }) = &peer.vps else {
            panic!("Ожидался частный маршрут")
        };
        assert_eq!(install_id, &p.id);
        assert_eq!(tunnel.proof, p.proof);
        assert_eq!(tunnel.port, 18088);
        assert!(
            serde_json::to_value(&settings)
                .unwrap()
                .get("archived")
                .is_none()
        );
        let saved = std::fs::read(&path).unwrap();
        assert_eq!(state.reopen(&net).await, Err("denied".into()));
        assert_eq!(std::fs::read(path).unwrap(), saved);
        assert!(!local_setup_allowed(data, &p.id).unwrap());
    }
}

#[tokio::test]
async fn vps_cancel_never_overwrites_a_finished_installation() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let p = active();
    p.save(dir).unwrap();
    let path = dir.join("vps.json");
    let before = std::fs::read(&path).unwrap();
    let net = Network::start(dir, dir, None, crate::network::Settings::default()).await;
    let state = Controller::default();
    let guard = state.task.lock().await;
    assert!(state.finish_cancel(&net, None, &p.id, guard).await.is_err());
    assert_eq!(std::fs::read(path).unwrap(), before);
}

#[test]
fn vps_cancelled_snapshot_matches_only_the_approved_previous_attempt() {
    let mut p = active();
    p.phase = Phase::Pending;
    p.reset_attempt = Some("ed".repeat(16));
    let mut reply = examined();
    reply["state"] = json!("staging");
    reply["step"] = json!("cancelled");
    assert!(!p.adopt_server(&serde_json::from_value(reply.clone()).unwrap()));
    assert_eq!(p.phase, Phase::Pending);
    reply["operation_id"] = json!(p.reset_attempt);
    let status = serde_json::from_value(reply).unwrap();
    assert!(p.adopt_server(&status));
    assert_eq!(
        p.continuation(&status, false),
        install::Continuation::Prepare
    );
}

#[test]
fn vps_old_response_and_incomplete_inspection_never_offer_reserved_tls_port() {
    let mut p = active();
    let mut value = examined();
    value["inspection"]["https_port"] = json!(null);
    p.update(&serde_json::from_value(value.clone()).unwrap())
        .unwrap();
    let view = serde_json::to_value(p.status("ready")).unwrap();
    assert_eq!(view["inspection"]["services"][0]["name"], "caddy");
    assert_eq!(view["inspection"]["https_port"], json!(null));
    value["inspection"]["version"] = json!(3);
    assert!(
        p.update(&serde_json::from_value(value.clone()).unwrap())
            .is_err()
    );
    value.as_object_mut().unwrap().remove("inspection");
    value.as_object_mut().unwrap().remove("https");
    let mut old = active();
    old.update(&serde_json::from_value(value).unwrap()).unwrap();
    let view = serde_json::to_value(old.status("ready")).unwrap();
    assert!(view["inspection"].is_null());
    assert_eq!(view["actions"], json!(["diagnose"]));
}

#[test]
fn vps_expired_certificate_hides_invitation_until_verified_renewal() {
    let mut p = active();
    p.root = Some(b"root".to_vec());
    p.published = true;
    p.workstation = Workstation::Ok;
    let legacy = p.status("ready");
    assert!(legacy.published && legacy.invitation.is_some());

    p.expires = Some(1);
    let expired = p.status("ready");
    assert!(expired.invitation.is_none() && !expired.published);
    assert!(expired.address.is_none() && expired.code.is_none());
    assert_eq!(expired.workstation, Workstation::Unchecked);
    assert!(p.renewal_due(2));

    p.expected_certificate = Some(Box::new(ExpectedCertificate {
        publication_id: "cd".repeat(16),
        endpoint: endpoint(),
        expires: i64::MAX,
        ca_sha256: p.root_hash().unwrap(),
    }));
    let mut response = pending();
    response["https"]["status"] = json!("confirmed");
    p.accept_diagnosis(serde_json::from_value(response).unwrap())
        .unwrap();
    assert!(p.status("ready").invitation.is_none());
    p.workstation = Workstation::Ok;
    p.published = true;
    let renewed = p.status("ready");
    assert_eq!(renewed.address.as_deref(), Some("192.0.2.44:18443"));
    assert!(renewed.published && renewed.invitation.is_some());
}

#[test]
fn vps_pending_cannot_inherit_a_published_invitation_or_another_authority() {
    let mut p = active();
    p.root = Some(b"root".to_vec());
    p.published = true;
    let mut value = pending();
    p.update(&serde_json::from_value(value.clone()).unwrap())
        .unwrap();
    let status = p.status("ready");
    assert!(!status.published);
    assert!(status.invitation.is_none());
    value["https"]["ca_sha256"] = json!("ab".repeat(32));
    assert!(
        p.update(&serde_json::from_value(value.clone()).unwrap())
            .is_err()
    );
    value = pending();
    value["https"]["ip"] = json!("192.0.2.45");
    assert!(
        p.update(&serde_json::from_value(value.clone()).unwrap())
            .is_err()
    );
    value = pending();
    value["install_id"] = json!("ef".repeat(16));
    assert!(
        p.update(&serde_json::from_value(value.clone()).unwrap())
            .is_err()
    );
}

#[test]
fn vps_active_ssh_channel_cannot_be_replaced_by_a_different_backend_port() {
    let mut p = active();
    let mut value = examined();
    value["api_port"] = json!(18088);
    assert!(p.update(&serde_json::from_value(value).unwrap()).is_err());
    assert_eq!(p.api_port, 8080);
}

fn endpoint() -> inspection::Endpoint {
    serde_json::from_value(
        json!({"ip":"192.0.2.44","bind":"10.0.0.2","source":"10.0.0.0/24","https_port":18443}),
    )
    .unwrap()
}

#[test]
fn vps_legacy_renewal_recovers_only_the_verified_pair_after_a_lost_reply() {
    let dir = tempfile::tempdir().unwrap();
    let mut profile = active();
    profile.root = Some(b"root".to_vec());
    profile.route = Some(Route::Ssh);
    profile.expires = Some(1);
    profile.tls_port = 18443;
    profile.expected_certificate = Some(Box::new(ExpectedCertificate {
        publication_id: "cd".repeat(16),
        endpoint: inspection::Endpoint {
            bind: "0.0.0.0".parse().unwrap(),
            source: "0.0.0.0/0".into(),
            ..endpoint()
        },
        expires: i64::MAX,
        ca_sha256: profile.root_hash().unwrap(),
    }));
    profile.save(dir.path()).unwrap();
    let mut reply = pending();
    reply["inspection"]["proxy"] = json!("legacy");
    reply["https"]["proxy"] = json!("legacy");
    reply["https"]["status"] = json!("confirmed");
    reply["https"]["bind"] = json!("0.0.0.0");
    reply["https"]["source"] = json!("0.0.0.0/0");
    let attempt = "cd".repeat(16);
    for (field, wrong, direct_expiry) in [
        ("publication_id", json!(null), i64::MAX),
        ("publication_id", json!("ab".repeat(16)), 1),
        ("bind", json!("10.0.0.2"), 1),
        ("local", json!("failed"), 1),
        ("rollback", json!("ok"), 1),
        ("rollback", json!("failed"), 1),
    ] {
        let mut p = Profile::read(dir.path()).unwrap().unwrap();
        let mut other = reply.clone();
        other["https"][field] = wrong;
        p.accept_diagnosis(serde_json::from_value(other.clone()).unwrap())
            .unwrap();
        assert_eq!(p.expires, Some(1), "{field}");
        assert!(p.expected_certificate.is_some());

        // Только прямой ответ старого установщика может не содержать номера.
        p.accept_https_reply(serde_json::from_value(other).unwrap(), Some(&attempt))
            .unwrap();
        assert_eq!(p.expires, Some(direct_expiry), "{field}");
        assert_eq!(p.expected_certificate.is_none(), direct_expiry == i64::MAX);
    }
    let mut p = Profile::read(dir.path()).unwrap().unwrap();
    p.accept_diagnosis(serde_json::from_value(reply).unwrap())
        .unwrap();
    assert_eq!(p.expires, Some(i64::MAX));
    assert!(p.expected_certificate.is_none());
    assert_eq!(p.route, Some(Route::Ssh));
    assert_eq!(p.address(), "192.0.2.44:18443");
    assert!(p.status("ready").invitation.is_none());
}

#[test]
fn vps_lost_publish_or_confirm_response_restores_only_the_matching_certificate() {
    let dir = tempfile::tempdir().unwrap();
    let mut profile = active();
    profile.root = Some(b"root".to_vec());
    let mut disk = serde_json::to_value(&profile).unwrap();
    disk["expected_certificate"] = json!({
        "publication_id": "cd".repeat(16), "expires": 5000000, "endpoint": endpoint(),
        "ca_sha256": profile.root_hash()
    });
    std::fs::write(dir.path().join(PROFILE), disk.to_string()).unwrap();
    for (field, wrong) in [
        ("publication_id", json!("ab".repeat(16))),
        ("source", json!("10.0.0.0/16")),
        ("bind", json!("10.0.0.3")),
    ] {
        let mut p = Profile::read(dir.path()).unwrap().unwrap();
        let mut response = pending();
        response["https"][field] = wrong;
        p.accept_diagnosis(serde_json::from_value(response).unwrap())
            .unwrap();
        assert_eq!(p.expires, None);
    }
    for state in ["confirmed", "pending"] {
        let mut p = Profile::read(dir.path()).unwrap().unwrap();
        let mut response = pending();
        response["https"]["status"] = json!(state);
        p.accept_diagnosis(serde_json::from_value(response).unwrap())
            .unwrap();
        assert_eq!(p.expires, Some(5000000));
        if state == "pending" {
            p.save(dir.path()).unwrap();
            p = Profile::read(dir.path()).unwrap().unwrap();
            let mut response = pending();
            response["https"]["status"] = json!("confirmed");
            p.accept_diagnosis(serde_json::from_value(response).unwrap())
                .unwrap();
        }
        assert!(p.renewal_due(5000000 - 86400));
        let mut off = examined();
        off["tls_port"] = json!(18443);
        p.accept_diagnosis(serde_json::from_value(off).unwrap())
            .unwrap();
        assert_eq!(p.expires, None);
    }
}

#[tokio::test]
async fn vps_cancelled_setup_keeps_a_distinct_attempt_after_reopening() {
    use tauri::Manager;
    for (_, db) in mw_db::testing::all_backends().await {
        let mut p = active();
        p.phase = Phase::Preparing;
        p.transfer = false;
        p.support_id = Some("ba".repeat(16));
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        p.save(data).unwrap();
        let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let net = Network::start(data, data, Some(core), crate::network::Settings::default()).await;
        let app = tauri::test::mock_app();
        app.manage(net);
        app.manage(Arc::new(Controller::default()));
        let events = diagnostics::capture(async {
            assert!(
                vps_cancel(app.state(), app.state(), None, p.id.clone())
                    .await
                    .unwrap()
                    .is_none()
            );
        })
        .await;
        let mut reopened = Profile::read(data).unwrap().unwrap();
        assert_eq!(reopened.phase, Phase::Pending);
        assert_eq!(reopened.previous_support_id, p.support_id);
        let last = reopened.support_id.clone().unwrap();
        assert!(events.iter().any(
            |(_, text)| text.contains(&last) && text.contains(p.support_id.as_deref().unwrap())
        ));
        reopened.begin().unwrap();
        assert_eq!(reopened.previous_support_id, Some(last));
    }
}

#[tokio::test]
async fn vps_review_never_uses_an_empty_database_scope() {
    let mut p = active();
    p.ssh_checked = true;
    p.update(&serde_json::from_value(examined()).unwrap())
        .unwrap();
    let state = Controller::default();
    crate::support::maintenance(async {
        assert!(state.offer(Some("sample"), &p).is_err());
        assert!(locked(&state.review).is_none());
    })
    .await;
}

#[test]
fn vps_installation_keeps_exact_approval_through_recovery_and_requires_docker_consent() {
    let mut p = active();
    p.phase = Phase::Pending;
    let mut value = examined();
    value["inspection"]["docker"] = json!("missing");
    value["inspection"]["engine_version"] = json!(null);
    value["inspection"]["compose_version"] = json!(null);
    p.update(&serde_json::from_value(value.clone()).unwrap())
        .unwrap();
    assert!(p.approve(false, Some(endpoint())).is_err());
    for (field, invalid) in [
        ("ip", json!("192.0.2.42")),
        ("bind", json!("10.0.0.4")),
        ("source", json!("10.0.0.4/24")),
        ("source", json!("10.0.0.0/33")),
        ("source", json!("10.0.0.0")),
        ("https_port", json!(8443)),
    ] {
        let mut bad = serde_json::to_value(endpoint()).unwrap();
        bad[field] = invalid;
        assert!(
            p.approve(true, Some(serde_json::from_value(bad).unwrap()))
                .is_err()
        );
    }
    p.approve(true, Some(endpoint())).unwrap();
    let dir = tempfile::tempdir().unwrap();
    p.begin().unwrap();
    p.save(dir.path()).unwrap();
    let saved = Profile::read(dir.path()).unwrap().unwrap();
    assert_eq!(
        serde_json::to_value(saved.approval).unwrap(),
        json!({
            "http_port":8080,"https_port":18443,"docker":"missing","engine_version":null,"compose_version":null
        })
    );
    assert_eq!(saved.endpoint, Some(endpoint()));
    assert!(saved.inspection.is_none());
    value["inspection"]["https_port"] = json!(null);
    let mut only_ssh = p;
    only_ssh
        .update(&serde_json::from_value(value).unwrap())
        .unwrap();
    assert!(only_ssh.approve(true, Some(endpoint())).is_err());
    only_ssh.approve(true, None).unwrap();
    assert!(!only_ssh.publish);
}

#[test]
fn vps_ssh_only_never_approves_the_inspected_tls_port() {
    let mut p = active();
    p.phase = Phase::Pending;
    let mut value = examined();
    value["tls_port"] = json!(18443);
    p.update(&serde_json::from_value(value.clone()).unwrap())
        .unwrap();
    p.approve(false, None).unwrap();
    p.begin().unwrap();
    let dir = tempfile::tempdir().unwrap();
    p.save(dir.path()).unwrap();
    let p = Profile::read(dir.path()).unwrap().unwrap();
    assert!(serde_json::to_value(&p.approval).unwrap()["https_port"].is_null());
    value["state"] = json!("staging");
    value["step"] = json!("database");
    value["operation_id"] = json!(p.attempt);
    value["tls_port"] = json!(8443);
    value["inspection"]["https_port"] = json!(null);
    value["inspection"]["services"] = json!([{"port":18443}, {"port":8443}]);
    assert!(
        p.staging_problem(&serde_json::from_value(value.clone()).unwrap())
            .is_none()
    );
    value["inspection"]["http_port"] = json!(18080);
    let (_, issue) = p
        .staging_problem(&serde_json::from_value(value).unwrap())
        .unwrap();
    assert_eq!(issue.unwrap().resource, "http");
}

#[test]
fn vps_verified_transfer_defers_a_changed_public_port_until_new_consent() {
    let mut p = active();
    p.phase = Phase::Pending;
    let mut value = examined();
    value["tls_port"] = json!(18443);
    p.update(&serde_json::from_value(value.clone()).unwrap())
        .unwrap();
    p.approve(false, Some(endpoint())).unwrap();
    p.phase = Phase::Activating;
    value["state"] = json!("staging");
    value["step"] = json!("verify");
    value["operation_id"] = json!(p.attempt);
    value["inspection"]["https_port"] = json!(18444);
    value["inspection"]["services"] = json!([{"port":18443}]);
    assert!(
        p.staging_problem(&serde_json::from_value(value.clone()).unwrap())
            .is_none()
    );
    value["state"] = json!("active");
    p.phase = Phase::Active;
    p.route = Some(Route::Ssh);
    p.ssh_checked = true;
    p.accept_diagnosis(serde_json::from_value(value).unwrap())
        .unwrap();
    assert_eq!(
        p.check_target(Action::Publish, &endpoint()),
        Err("occupied".into())
    );
    assert_eq!(p.endpoint, Some(endpoint()));
    assert!(!p.published);
}

#[test]
fn vps_empty_status_preserves_approved_ports_until_the_same_transfer_is_prepared() {
    use super::super::install::Continuation;
    let mut profile = active();
    profile.phase = Phase::Pending;
    let mut inspected = examined();
    inspected["state"] = json!("empty");
    inspected["install_id"] = json!("");
    inspected["operation_id"] = json!(null);
    inspected["api_port"] = json!(18080);
    inspected["tls_port"] = json!(18443);
    inspected["inspection"]["http_port"] = json!(18080);
    inspected["inspection"]["services"] = json!([{"port":8080}, {"port":8443}]);
    profile
        .update(&serde_json::from_value(inspected.clone()).unwrap())
        .unwrap();
    profile.approve(false, Some(endpoint())).unwrap();
    profile.begin().unwrap();
    for ports in [json!({"api_port":8080, "tls_port":8443}), json!({})] {
        let mut status = ports;
        for key in [
            "state",
            "install_id",
            "operation_id",
            "ok",
            "busy",
            "public",
            "free_bytes",
        ] {
            status[key] = inspected[key].clone();
        }
        let status: Reply = serde_json::from_value(status).unwrap();
        let mut p = profile.clone();
        assert_eq!(p.continuation(&status, false), Continuation::Prepare);
        p.update(&status).unwrap();
        assert_eq!((p.api_port, p.tls_port), (18080, 18443));
        assert_eq!(p.inspection.as_ref().unwrap().services.len(), 2);
        assert_eq!(p.approval, profile.approval);
        assert_eq!(p.endpoint, Some(endpoint()));
        let mut prepared = inspected.clone();
        prepared["install_id"] = json!(p.id);
        prepared["operation_id"] = json!(p.attempt);
        prepared["state"] = json!("staging");
        prepared["step"] = json!("database");
        assert!(p.matches_staging(&serde_json::from_value(prepared.clone()).unwrap()));
        prepared["tls_port"] = json!(8443);
        assert!(!p.matches_staging(&serde_json::from_value(prepared).unwrap()));
        let mut conflict = inspected.clone();
        conflict["ok"] = json!(false);
        conflict["error"] = json!("port");
        conflict["inspection"]["https_port"] = json!(18444);
        conflict["issue"] = json!({"stage":"port","code":"occupied","resource":"https",
            "source":"server","checked_at":100,"expected":"18443","actual":"18444"});
        p.record_install_failure(&serde_json::from_value(conflict).unwrap());
        assert!(p.can_reinspect());
        assert_eq!(p.issue.as_ref().unwrap().expected.as_deref(), Some("18443"));
        assert_eq!(p.inspection.as_ref().unwrap().https_port, Some(18444));
        assert_eq!(p.approval, profile.approval);
    }
}

#[tokio::test]
async fn vps_review_is_bound_to_session_host_version_state_and_consumed_once() {
    let state = Controller::default();
    let mut p = active();
    p.update(&serde_json::from_value(examined()).unwrap())
        .unwrap();
    p.ssh_checked = true;
    let token = Some("owner");
    crate::support::maintenance(async {
        crate::support::authorize_maintenance(Some(format!("vps-legacy-{}", p.id))).unwrap();
        for change in ["session", "fingerprint", "version", "revision", "double"] {
            let status = state.offer(token, &p).unwrap();
            assert!(status.actions.contains(&"publish"));
            let id = status.review_id.unwrap();
            let mut other = p.clone();
            let mut session = token;
            match change {
                "session" => session = Some("another"),
                "fingerprint" => other.proof.fingerprint.push('!'),
                "version" => other.version = Some("0.2.3".into()),
                "revision" => other.https.as_mut().unwrap().revision = Some("55".repeat(32)),
                _ => Review::consume(locked(&state.review).take(), token, &p, &id, "publish")
                    .unwrap(),
            }
            assert!(
                Review::consume(
                    locked(&state.review).take(),
                    session,
                    &other,
                    &id,
                    "publish"
                )
                .is_err(),
                "{change}"
            );
        }
    })
    .await;
}

#[test]
fn vps_open_ssh_requires_a_verified_alternative_for_an_actual_https_owner() {
    let mut p = active();
    p.ssh_checked = true;
    assert!(!p.actions().contains(&"open_ssh"));
    p.route = Some(Route::Https);
    p.ssh_checked = false;
    assert!(!p.actions().contains(&"open_ssh"));
    p.ssh_checked = true;
    assert!(p.actions().contains(&"open_ssh"));
    p.route = Some(Route::Ssh);
    assert!(!p.actions().contains(&"open_ssh"));
}

#[test]
fn vps_pending_rule_is_explicit_and_never_accepted_for_another_endpoint() {
    use super::super::inspection::Action;
    let mut p = active();
    p.root = Some(b"root".to_vec());
    p.update(&serde_json::from_value(pending()).unwrap())
        .unwrap();
    p.ssh_checked = true;
    p.workstation = Workstation::Failed;
    p.issue = Some(Box::new(Issue::client("tcp", "timeout", &p.address())));
    assert!(p.actions().contains(&"allow"));
    assert!(p.actions().contains(&"cancel"));
    assert!(!p.actions().contains(&"confirm"));
    let id = "11".repeat(16);
    let request = p.change_request(Action::Allow, &endpoint(), &id).unwrap();
    assert_eq!(
        request,
        json!({"install_id":"aa".repeat(16),"operation_id":id,
        "ip":"192.0.2.44","bind":"10.0.0.2","source":"10.0.0.0/24","https_port":18443,
        "publication_id":"cd".repeat(16),"revision":"33".repeat(32)})
    );
    let mut changed = endpoint();
    changed.source = "0.0.0.0/0".into();
    assert!(p.change_request(Action::Allow, &changed, &id).is_err());
    for rule in [
        "inactive", "existing", "unknown", "denied", "owned", "changed", "conflict",
    ] {
        p.https.as_mut().unwrap().rule = rule.into();
        assert!(!p.actions().contains(&"allow"));
    }
    p.https.as_mut().unwrap().rule = "available".into();
    p.https.as_mut().unwrap().local = "failed".into();
    assert!(!p.actions().contains(&"allow"));
    assert!(p.actions().contains(&"cancel"));
    p.https.as_mut().unwrap().status = "confirmed".into();
    assert!(!p.actions().contains(&"cancel"));
}

#[tokio::test]
async fn vps_server_success_then_refused_tcp_never_publishes_or_loses_the_attempt() {
    use mw_core::Clock;
    let mut p = active();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    p.proof.target.ip = std::net::Ipv4Addr::LOCALHOST;
    let ca = identity::Authority::generate(mw_core::SystemClock.now_utc().timestamp()).unwrap();
    p.root = Some(ca.der().unwrap());
    p.tls_port = 18443;
    let mut response = pending();
    response["https"]["status"] = json!("confirmed");
    response["https"]["ca_sha256"] = json!(p.root_hash());
    response["https"]["ip"] = json!("127.0.0.1");
    p.update(&serde_json::from_value(response.clone()).unwrap())
        .unwrap();
    p.published = true;
    p.tls_port = port;
    let attempt = "fe".repeat(16);
    let events = diagnostics::capture(async {
        diagnostics::attempt(&p.id.clone(), "Установка", async {
            diagnostics::https_attempt(&attempt, "Публикация HTTPS", Action::Publish, async {
                p.test_workstation().await;
                Ok(p.status("ready"))
            })
            .await?;
            Ok(())
        })
        .await
        .unwrap();
    })
    .await;
    assert!(events.iter().any(|(failed, text)| *failed
        && text.contains("confirmed")
        && text.contains("tcp/refused")));
    assert!(
        events
            .last()
            .is_some_and(|(failed, text)| !failed && text.contains("выполнено"))
    );
    p.tls_port = 18443;
    let dir = tempfile::tempdir().unwrap();
    p.save(dir.path()).unwrap();
    let mut p = Profile::read(dir.path()).unwrap().unwrap();
    response["https"]["revision"] = json!(null);
    response["https"]["local"] = json!("unchecked");
    p.update(&serde_json::from_value(response).unwrap())
        .unwrap();
    let status = p.status("ready");
    assert!(!status.published);
    assert!(status.invitation.is_none());
    assert_eq!(status.https.unwrap().local, "ok");
    let issue = status.issue.unwrap();
    assert_eq!(issue.source, "workstation");
    assert_eq!(issue.stage, "tcp");
    assert_eq!(issue.code, "refused");
    assert_eq!(status.support_id, Some(attempt));
}

#[tokio::test]
async fn journal_switch_does_not_promote_a_preparatory_failure_to_the_final_result() {
    let mut p = active();
    p.root = Some(b"root".to_vec());
    p.route = Some(Route::Ssh);
    let mut reply = pending();
    reply["https"]["status"] = json!("confirmed");
    let events = diagnostics::capture(async {
        diagnostics::https_attempt(
            &"ef".repeat(16),
            "Доступ коллег",
            Action::Allow,
            async {
                p.failure(
                    "publish_failed",
                    Issue::client("tcp", "timeout", &p.address()),
                );
                p.accept_diagnosis(serde_json::from_value(reply).unwrap())?;
                p.issue = None;
                p.problem = None;
                p.workstation = Workstation::Ok;
                p.published = true;
                Ok(p.status("ready"))
            },
        )
        .await
        .unwrap();
    })
    .await;
    assert!(
        events
            .iter()
            .any(|(failed, text)| *failed && text.contains("tcp/timeout"))
    );
    let (failed, end) = events.last().unwrap();
    assert!(
        !failed && end.contains("confirmed") && !end.contains("timeout"),
        "{end}"
    );
}

#[test]
fn vps_arbitrary_commands_and_extra_fields_are_rejected() {
    for invalid in [
        json!({"kind":"boot"}),
        json!({"kind":"rollback"}),
        json!({"kind":"allow"}),
        json!({"kind":"diagnose","endpoint":endpoint()}),
        json!({"kind":"publish","endpoint":endpoint(),"review_id":"ab".repeat(16),"cmd":"free-form"}),
    ] {
        assert!(serde_json::from_value::<inspection::Selection>(invalid).is_err());
    }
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

#[tokio::test]
async fn backup_is_saved_without_hard_link_support() {
    use super::super::maintenance::*;
    use std::{fs, io, path::Path};
    fn unsupported(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "synthetic-fs"))
    }
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("archive");
    let dest = dir.path().join("saved");
    let digest = hex::encode(Sha256::digest(b"test"));
    fs::write(&source, b"test").unwrap();
    let events = diagnostics::capture(async {
        save_archive(&source, &dest, 4, &digest, unsupported)
            .await
            .unwrap();
    })
    .await;
    verify_archive(&dest, 4, &digest).unwrap();
    assert!(
        events
            .iter()
            .any(|(failed, message)| *failed && message.contains("synthetic-fs"))
    );
    fs::write(&dest, b"keep").unwrap();
    for error in [io::ErrorKind::AlreadyExists, io::ErrorKind::Unsupported] {
        assert!(
            save_archive(&source, &dest, 4, &digest, move |_, _| Err(error.into()))
                .await
                .is_err()
        );
        assert_eq!(fs::read(&dest).unwrap(), b"keep");
    }
    let bad = dir.path().join("bad");
    assert!(
        save_archive(&source, &bad, 4, "wrong", unsupported)
            .await
            .is_err()
    );
    assert!(!bad.exists());
    assert_eq!(fs::read(&source).unwrap(), b"test");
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
    remote.step = "verify".into();
    remote.api_port = Some(profile.api_port);
    remote.tls_port = Some(profile.tls_port);
    assert_eq!(profile.continuation(&remote, true), Continuation::Activate);
    assert_eq!(profile.continuation(&remote, false), Continuation::Stop);
    for step in ["cancelled", "resetting", "prepare", "future"] {
        remote.step = step.into();
        assert_eq!(profile.continuation(&remote, true), Continuation::Stop);
    }
    remote.step = "verify".into();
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
    profile.begin().unwrap();
    assert_eq!(profile.phase, Phase::Preparing);
    assert!(profile.editing(Some(&profile.id)));
    assert!(!profile.editing(None));
    assert!(!profile.editing(Some(&new_id().unwrap())));
    profile.phase = Phase::Activating;
    profile.begin().unwrap();
    assert_eq!(profile.phase, Phase::Activating);
    assert_eq!(profile.attempt, attempt);
}

#[tokio::test]
async fn server_cause_survives_late_rollback_and_missing_steps() {
    let mut response = data();
    response["ok"] = json!(false);
    response["error"] = json!("proxy");
    response["issue"] = json!({"stage":"https_local","code":"tcp","resource":"192.0.2.10:8443",
        "expected":"200","actual":"timeout","source":"server","checked_at":100});
    response["https"] = json!({"proxy":"legacy","status":"failed","local":"unchecked","rule":"unknown",
        "rollback":"failed","backup_ready":false,
        "rollback_issue":{"stage":"ownership","code":"foreign","resource":"nginx.service","source":"server","checked_at":101}});
    let reply: Reply = serde_json::from_value(response).unwrap();
    let events = diagnostics::capture(async { reply.record("publish") }).await;
    let first = events
        .iter()
        .position(|(failed, text)| {
            *failed
                && text.contains("https_local")
                && text.contains("timeout")
                && text.contains("192.0.2.10:8443")
        })
        .unwrap();
    let second = events
        .iter()
        .position(|(failed, text)| {
            *failed && text.contains("ownership") && text.contains("nginx.service")
        })
        .unwrap();
    assert!(first < second);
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
#[test]
fn vps_migration_needs_verified_backup_old_endpoint_and_manual_confirmation_even_after_allow() {
    let mut p = active();
    p.root = Some(b"root".to_vec());
    let mut response = pending();
    response["inspection"]["proxy"] = json!("legacy");
    response["https"]["proxy"] = json!("legacy");
    response["https"]["status"] = json!("confirmed");
    response["https"]["bind"] = json!("0.0.0.0");
    response["https"]["source"] = json!("0.0.0.0/0");
    p.update(&serde_json::from_value(response).unwrap())
        .unwrap();
    p.ssh_checked = true;
    let legacy = p.https.as_ref().unwrap().endpoint().unwrap();
    assert!(p.check_target(Action::Renew, &legacy).is_ok());
    assert!(!p.actions().contains(&"migrate"));
    p.https.as_mut().unwrap().backup_ready = true;
    assert!(!p.actions().contains(&"migrate"));
    p.workstation = Workstation::Ok;
    assert!(p.check_target(Action::Migrate, &legacy).is_err());
    let request = p
        .change_request(Action::Migrate, &endpoint(), &"ef".repeat(16))
        .unwrap();
    assert_eq!(request["mode"], "migrate");
    assert_eq!(request["bind"], "10.0.0.2");
    assert!(request.get("publication_id").is_none());
    p.update(&serde_json::from_value(pending()).unwrap())
        .unwrap();
    assert!(p.auto_confirm(Action::Publish));
    assert!(p.auto_confirm(Action::Allow));
    assert!(!p.auto_confirm(Action::Diagnose));
    p.https.as_mut().unwrap().deadline = Some(i64::MAX);
    assert!(!p.auto_confirm(Action::Migrate));
    assert!(!p.auto_confirm(Action::Allow));
    assert!(p.actions().contains(&"confirm"));
    p.https.as_mut().unwrap().deadline = Some(1);
    assert!(!p.actions().contains(&"confirm"));
}

#[test]
fn vps_missing_revision_or_unknown_state_is_read_only() {
    let mut p = active();
    p.ssh_checked = true;
    let mut value = examined();
    value["https"]["revision"] = json!(null);
    assert!(
        p.accept_diagnosis(serde_json::from_value(value).unwrap())
            .is_err()
    );
    let mut value = examined();
    value["https"]["status"] = json!("other");
    assert!(
        p.accept_diagnosis(serde_json::from_value(value).unwrap())
            .is_err()
    );
    let mut value = examined();
    value["ok"] = json!(false);
    value["error"] = json!("conflict");
    value["issue"] = json!({"stage":"ownership","code":"foreign","resource":"nginx.service","source":"server","checked_at":100});
    assert!(
        p.accept_diagnosis(serde_json::from_value(value).unwrap())
            .is_err()
    );
    assert_eq!(p.issue.as_ref().unwrap().code, "foreign");
    assert!(!p.actions().contains(&"publish"));
}

#[tokio::test]
async fn vps_port_changed_after_review_offers_fresh_port_instead_of_wrong_permissions() {
    let mut p = active();
    p.ssh_checked = true;
    p.update(&serde_json::from_value(examined()).unwrap())
        .unwrap();
    let state = Controller::default();
    crate::support::maintenance(async {
        crate::support::authorize_maintenance(Some(format!("vps-legacy-{}", p.id))).unwrap();
        let old = state.offer(Some("user"), &p).unwrap().review_id.unwrap();
        let mut next = examined();
        next["inspection"]["https_port"] = json!(18444);
        next["https"]["revision"] = json!("99".repeat(32));
        p.accept_diagnosis(serde_json::from_value(next).unwrap())
            .unwrap();
        assert_eq!(
            Review::consume(
                locked(&state.review).take(),
                Some("user"),
                &p,
                &old,
                "publish"
            ),
            Err("occupied".into())
        );
        assert_eq!(
            p.check_target(Action::Publish, &endpoint()),
            Err("occupied".into())
        );
        let mut corrected = endpoint();
        corrected.https_port = 18444;
        assert!(p.check_target(Action::Publish, &corrected).is_ok());
    })
    .await;
}

#[test]
fn vps_verified_legacy_route_cannot_silently_replace_the_public_port() {
    let mut p = active();
    p.root = Some(b"root".to_vec());
    p.route = Some(Route::Https);
    p.published = true;
    let mut value = pending();
    value["https"]["status"] = json!("confirmed");
    assert!(
        p.accept_diagnosis(serde_json::from_value(value).unwrap())
            .is_err()
    );
    assert_eq!(p.tls_port, 8443);
    assert!(!p.status("ready").published);
}

#[test]
fn vps_legacy_profile_survives_without_credentials_and_refuses_unsafe_extension() {
    let dir = tempfile::tempdir().unwrap();
    let p = active();
    let data = json!({"id":p.id,"proof":p.proof,"transfer":true,"publish":true,"phase":"Active",
        "attempt":p.attempt,"remembered":true,"api_port":8080,"tls_port":8443,
        "published":false,"version":"0.2.2","problem":"publish_failed"});
    let path = dir.path().join(PROFILE);
    std::fs::write(&path, data.to_string()).unwrap();
    let mut saved = Profile::read(dir.path()).unwrap().unwrap();
    assert_eq!(saved.route, Some(Route::Ssh));
    saved.ssh_checked = true;
    saved
        .accept_diagnosis(serde_json::from_value(examined()).unwrap())
        .unwrap();
    assert!(saved.actions().contains(&"publish"));
    saved.save(dir.path()).unwrap();
    let mut restored: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(restored["problem"], "publish_failed");
    restored["format"] = json!(99);
    std::fs::write(&path, restored.to_string()).unwrap();
    assert!(Profile::read(dir.path()).is_err());
}

#[tokio::test]
async fn vps_review_cannot_cross_databases_with_the_same_host_and_installation() {
    let mut p = active();
    p.ssh_checked = true;
    p.update(&serde_json::from_value(examined()).unwrap())
        .unwrap();
    let state = Controller::default();
    let review = crate::support::maintenance(async {
        crate::support::authorize_maintenance(Some(format!("vps-{}-{}", p.id, "aa".repeat(16))))
            .unwrap();
        state.offer(Some("sample"), &p).unwrap().review_id.unwrap()
    })
    .await;
    crate::support::maintenance(async {
        crate::support::authorize_maintenance(Some(format!("vps-{}-{}", p.id, "bb".repeat(16))))
            .unwrap();
        assert!(
            Review::consume(
                locked(&state.review).take(),
                Some("sample"),
                &p,
                &review,
                "publish"
            )
            .is_err()
        );
    })
    .await;
}

#[test]
fn vps_reinspection_only_before_staging_and_after_a_confirmed_conflict() {
    let mut p = active();
    p.phase = Phase::Preparing;
    let status =
        |p: &Profile| serde_json::to_value(p.status("paused")).unwrap()["can_reinspect"].clone();
    assert_eq!(status(&p), false);
    let mut reply = examined();
    reply["state"] = json!("empty");
    reply["install_id"] = json!("");
    reply["ok"] = json!(false);
    reply["error"] = json!("conflict");
    reply["issue"] = json!({"stage":"ownership","code":"foreign",
        "resource":"mywork.service","checked_at":100,"source":"server"});
    p.record_install_failure(&serde_json::from_value(reply).unwrap());
    assert_eq!(status(&p), true);
    assert_eq!(
        serde_json::to_value(p.status("checking")).unwrap()["can_reinspect"],
        false
    );
    for phase in [Phase::Staging, Phase::Activating, Phase::Active] {
        p.phase = phase;
        assert_eq!(status(&p), false);
    }
}

#[test]
fn vps_reinspection_never_replaces_own_staging_while_local_phase_is_preparing() {
    let mut p = active();
    p.phase = Phase::Preparing;
    let mut reply = examined();
    reply["state"] = json!("staging");
    reply["step"] = json!("prepare");
    reply["ok"] = json!(false);
    reply["error"] = json!("docker");
    reply["issue"] = json!({"stage":"docker","code":"stopped","resource":"docker.service",
        "source":"server","checked_at":100});
    p.record_install_failure(&serde_json::from_value(reply.clone()).unwrap());
    assert!(!p.can_reinspect() && !p.verify_staging());
    reply["operation_id"] = json!(p.attempt);
    p.record_install_failure(&serde_json::from_value(reply).unwrap());
    let persisted = serde_json::to_value(&p).unwrap();
    let restored: Profile = serde_json::from_value(persisted).unwrap();
    let status = serde_json::to_value(restored.status("paused")).unwrap();
    assert_eq!(status["can_reinspect"], false);
    assert_eq!(status["verify_staging"], true);
}

#[test]
fn vps_reinspection_rejects_an_unrelated_cancelled_snapshot_and_preserves_a_known_one() {
    use super::super::install::Continuation;
    let mut profile = active();
    profile.phase = Phase::Preparing;
    let mut value = examined();
    value["state"] = json!("staging");
    value["step"] = json!("cancelled");
    value["ok"] = json!(false);
    value["error"] = json!("port");
    value["issue"] = json!({"stage":"port","code":"occupied","resource":"https",
        "source":"server","checked_at":100,"expected":"8443","actual":"18443"});
    let reply: Reply = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(profile.continuation(&reply, false), Continuation::Stop);
    let mut unknown: Reply = serde_json::from_value(value.clone()).unwrap();
    unknown.operation_id = Some(profile.attempt.clone());
    unknown.step = "future".into();
    assert_eq!(profile.continuation(&unknown, false), Continuation::Stop);
    let mut persisted = serde_json::to_value(&profile).unwrap();
    persisted["reset_attempt"] = value["operation_id"].clone();
    let mut restored: Profile = serde_json::from_value(persisted).unwrap();
    restored.record_install_failure(&reply);
    assert!(restored.verify_staging());
    assert_eq!(restored.continuation(&reply, false), Continuation::Prepare);
    assert_eq!(restored.continuation(&reply, true), Continuation::Stop);
    value["step"] = json!("verify");
    let wrong = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(restored.continuation(&wrong, false), Continuation::Stop);
    value["state"] = json!("empty");
    value["install_id"] = json!("");
    value["operation_id"] = json!(null);
    let empty = serde_json::from_value(value).unwrap();
    assert_eq!(restored.continuation(&empty, false), Continuation::Stop);
}

#[tokio::test]
async fn diagnosis_includes_actual_services_times_outputs_and_skipped_check() {
    let mut value = examined();
    let mut steps = vec![json!({"message":"старый шаг","failed":false,"ms":12}); 103];
    let message = format!(
        "{}\nStatus: active · token=лексема · {}",
        "x".repeat(1800),
        "ab".repeat(32)
    );
    steps.push(json!({"message":message,"failed":false,"ms":107,"at_ms":1743000000123i64}));
    value["steps"] = json!(steps);
    let reply: Reply = serde_json::from_value(value).unwrap();
    let mut p = active();
    let events = diagnostics::capture(async {
        reply.record("diagnose");
        p.accept_diagnosis(reply).unwrap();
        p.test_workstation().await;
    })
    .await;
    let text = events
        .into_iter()
        .map(|e| e.1)
        .collect::<Vec<_>>()
        .join("\n");
    for part in [
        "старый шаг",
        "2025-03-26T",
        "107 мс",
        &message,
        "443",
        "caddy",
        "10.0.0.2",
        "10.0.0.0/24",
        "Docker",
        "28.3.0",
        "2.38",
        "UFW",
        "active",
        "18443",
        "публикация выключена",
        "3000",
    ] {
        assert!(text.contains(part), "Пропуск: {part}");
    }
}

#[tokio::test]
async fn interrupted_first_publication_keeps_installation_link_and_actual_error() {
    let installation = "77".repeat(16);
    let publication = "88".repeat(16);
    let events = diagnostics::capture(async {
        diagnostics::attempt(&installation, "Установка", async {
            diagnostics::activated(false);
            let result = diagnostics::https_attempt(
                &publication,
                "Публикация HTTPS",
                Action::Publish,
                async { Err("ssh_forwarding".into()) },
            )
            .await;
            assert_eq!(result.err().as_deref(), Some("ssh_forwarding"));
            Ok(())
        })
        .await
        .unwrap();
    })
    .await;
    let error = events
        .iter()
        .find(|(fail, text)| *fail && text.contains("ssh_forwarding"))
        .unwrap();
    assert!(
        error.1.contains(&installation) && error.1.contains("прервано"),
        "{}",
        error.1
    );
    assert!(!events.last().unwrap().0);
}

#[tokio::test]
async fn successful_diagnosis_reports_saved_publication_failure_as_history() {
    let mut p = active();
    let previous = "ae".repeat(16);
    p.link_attempt(&previous);
    let attempt = "bc".repeat(16);
    let mut reply = examined();
    reply["https"]["issue"] = json!({"stage":"port","code":"occupied","source":"server","resource":"8443",
        "checked_at":12,"expected":"free","actual":"nginx"});
    let events = diagnostics::capture(async {
        let view =
            diagnostics::https_attempt(&attempt, "Доступ коллег", Action::Diagnose, async {
                let reply: Reply = serde_json::from_value(reply).unwrap();
                reply.record("diagnose");
                p.accept_diagnosis(reply)?;
                p.test_workstation().await;
                Ok(p.status("ready"))
            })
            .await
            .unwrap();
        assert_eq!(view.issue.as_ref().unwrap().code, "occupied");
        assert_eq!(view.previous_support_id, Some(previous.clone()));
    })
    .await;
    let (failed, last) = events.last().unwrap();
    assert!(
        !failed
            && last.contains("публикация off")
            && last.contains("Сохранённая причина")
            && last.contains("port/occupied"),
        "{events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|(failed, line)| *failed && line.contains("port/occupied")),
        "{events:?}"
    );
}

#[tokio::test]
async fn journal_does_not_reassign_a_saved_issue_to_a_new_change() {
    let mut profile = active();
    let old = "01".repeat(16);
    let new = "02".repeat(16);
    profile.link_attempt(&old);
    let mut reply = examined();
    reply["https"]["issue"] = json!({"stage":"port","code":"occupied","source":"server","resource":"https",
        "checked_at":12,"expected":"free","actual":"nginx"});
    crate::support::scope(&new, async {
        profile.accept_preflight(serde_json::from_value(reply).unwrap())?;
        profile.test_workstation().await;
        // На этом этапе чтение ключа может вернуть store_locked. Старая
        // причина не должна иметь номера текущего изменения.
        assert_ne!(profile.support_id.as_deref(), Some(new.as_str()));
        assert_eq!(profile.support_id.as_deref(), Some(old.as_str()));
        Err::<(), String>("store_locked".into())
    })
    .await
    .err()
    .unwrap();
}

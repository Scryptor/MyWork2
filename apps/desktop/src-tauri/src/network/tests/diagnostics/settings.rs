//! Реальные сокеты слушают только loopback. Набор видимых адресов
//! имитирует подключения главного компьютера к сетям мастерской.
use super::*;
use crate::network::{
    diagnostics::{Adapter, DiagnosticConfig, page::DOWNLOAD},
    tests::ports::spare_listener,
};

const ADAPTER: Adapter = Adapter {
    ip: LAN,
    mask: MASK,
    interface_id: Some([1; 32]),
};
const OTHER: Adapter = Adapter {
    ip: Ipv4Addr::new(10, 6, 0, 9),
    mask: MASK,
    interface_id: Some([2; 32]),
};

async fn new_host(core: &Core, data: &Path) -> Host {
    let mut host = Host::start(core, data, data, 0, true).await.unwrap();
    host.distribution.test_network(&[ADAPTER]);
    host
}

async fn admin(core: &Core) -> String {
    login_for_update(
        core,
        "управляющий",
        &[Permission::SettingsManage, Permission::UsersManage],
    )
    .await
}

async fn attach(net: &Network, mut host: Host, config: DiagnosticConfig) {
    let mut state = net.state.lock().await;
    state.settings.diagnostics = Some(config);
    state.settings.host = Some(host.port);
    host.resume_diagnostics(config, None).await;
    state.host = Some(host);
}

async fn address(port: u16, path: &str) -> reqwest::Response {
    diagnostics_page::client()
        .get(format!("http://127.0.0.1:{port}{path}"))
        .header("Host", format!("{LAN}:{port}"))
        .send()
        .await
        .unwrap()
}

async fn closed(port: u16) -> bool {
    tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .is_err()
}

#[test]
fn legacy_settings_stay_readable_and_choose_an_interface_only_unambiguously() {
    let old: Settings = serde_json::from_str(r#"{"host":8443}"#).unwrap();
    assert!(old.diagnostics.is_none());
    let previous = DiagnosticConfig::initial(false, &[ADAPTER]);
    assert!(previous.share && !previous.receive);
    assert_eq!(previous.adapter, Some(ADAPTER));
    let new = DiagnosticConfig::initial(true, &[ADAPTER]);
    assert!(new.share && new.receive);
    assert_eq!(new.port, 37410);
    assert_eq!(new.adapter, Some(ADAPTER));
    for adapters in [&[][..], &[ADAPTER, OTHER][..]] {
        assert_eq!(DiagnosticConfig::initial(true, adapters).adapter, None);
    }
    let network = |ip, mask| Adapter {
        ip,
        mask,
        ..ADAPTER
    };
    let one = network(LAN, MASK);
    let list = vec![
        one,
        one,
        network(Ipv4Addr::LOCALHOST, MASK),
        network(Ipv4Addr::new(169, 254, 12, 16), MASK),
        network(OTHER.ip, Ipv4Addr::new(255, 0, 255, 0)),
    ];
    assert_eq!(Adapter::list(&list), [ADAPTER]);
    let same_address = Adapter {
        interface_id: OTHER.interface_id,
        ..ADAPTER
    };
    assert!(Adapter::list(&[one, same_address]).is_empty());
    assert!(Subnet::find(LAN, &[one, same_address]).is_none());
    assert!(!Subnet::find(LAN, &[one]).unwrap().present(&[same_address]));
    assert!(Adapter::list(&[one, network(LAN, Ipv4Addr::new(255, 255, 0, 0))]).is_empty());
}

#[tokio::test]
async fn host_checkbox_status_url_archive_and_shutdown_agree() {
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let token = admin(&core).await;
        let net = Network::start(data, data, Some(core.clone()), Settings::default()).await;
        let host = new_host(&core, data).await;
        let main = host.port;
        let source = spare_listener().await.local_addr().unwrap().port();
        let config = DiagnosticConfig {
            port: source,
            ..host.diagnostic_defaults(true)
        };
        attach(&net, host, config).await;
        let initial = net.diagnostics_status(&token).await.unwrap();
        assert_eq!(initial.config, config);
        assert!(initial.package.is_none());
        assert_eq!(initial.receive_address, Some(format!("{LAN}:{main}")));
        let url = format!("http://{LAN}:{source}/");
        assert_eq!(initial.page_url.as_ref(), Some(&url));
        assert_eq!(net.diagnostics_url(&token).await.unwrap(), url);
        assert_eq!(initial.code, tls::code(&initial.fingerprint));
        assert!(
            address(source, "/")
                .await
                .text()
                .await
                .unwrap()
                .contains("Выбрать ZIP")
        );
        assert_eq!(
            address(source, DOWNLOAD).await.status(),
            StatusCode::NOT_FOUND
        );
        let original = diagnostics_page::source(data);
        let installed = net
            .install_diagnostic_file(&token, data.join("источник.zip"))
            .await
            .unwrap();
        assert_eq!(installed.package.unwrap().size, original.len() as u64);
        assert_eq!(
            address(source, DOWNLOAD).await.bytes().await.unwrap(),
            original
        );

        let grant = offer(net.state.lock().await.host.as_ref().unwrap()).await;
        let only_page = DiagnosticConfig {
            receive: false,
            ..config
        };
        let shown = net.configure_diagnostics(&token, only_page).await.unwrap();
        assert!(shown.receive_address.is_none() && shown.page_url.is_some());
        assert_eq!(address(source, "/").await.status(), StatusCode::OK);
        let only_reports = DiagnosticConfig {
            share: false,
            ..config
        };
        let shown = net
            .configure_diagnostics(&token, only_reports)
            .await
            .unwrap();
        assert!(shown.receive_address.is_some() && shown.page_url.is_none());
        assert!(closed(source).await);
        assert!(net.diagnostics_url(&token).await.is_err());
        {
            let state = net.state.lock().await;
            let host = state.host.as_ref().unwrap();
            assert!(offer(host).await.valid());
            let item = queued(data, chosen(host), 1050);
            assert_eq!(
                submit(host, grant, &payload(&item)).await.0,
                StatusCode::FORBIDDEN
            );
        }

        let off = DiagnosticConfig {
            share: false,
            receive: false,
            adapter: None,
            ..config
        };
        net.configure_diagnostics(&token, off).await.unwrap();
        net.stop().await;
        let settings = Settings::read(data).unwrap();
        assert_eq!(settings.diagnostics, Some(off));
        let next = new_host(&core, data).await;
        attach(&net, next, settings.diagnostics.unwrap()).await;
        let shown = net.diagnostics_status(&token).await.unwrap();
        assert!(shown.receive_address.is_none() && shown.page_url.is_none());
        assert!(shown.package.is_some());
        assert!(closed(source).await);
        net.configure_diagnostics(&token, config).await.unwrap();
        assert_eq!(address(source, "/").await.status(), StatusCode::OK);
        net.stop().await;
        assert!(closed(source).await);
        assert!(net.diagnostics_status(&token).await.is_err());
    }
}

#[tokio::test]
async fn port_conflicts_and_failed_save_preserve_old_page_address_and_grants() {
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let token = admin(&core).await;
        let net = Network::start(data, data, Some(core.clone()), Settings::default()).await;
        let mut host = new_host(&core, data).await;
        let main = host.port;
        let phone = spare_listener().await;
        let mobile = phone.local_addr().unwrap().port();
        host.attach(
            &core,
            PreparedPhone::plain(phone, Ipv4Addr::BROADCAST, false).unwrap(),
        );
        let other = spare_listener().await;
        let occupied = other.local_addr().unwrap().port();
        let port = spare_listener().await.local_addr().unwrap().port();
        let config = DiagnosticConfig {
            port,
            ..host.diagnostic_defaults(true)
        };
        attach(&net, host, config).await;
        let previous = net.diagnostics_status(&token).await.unwrap();
        for bad in [main, mobile, occupied, 0] {
            let error = net
                .configure_diagnostics(
                    &token,
                    DiagnosticConfig {
                        port: bad,
                        ..config
                    },
                )
                .await
                .err()
                .unwrap();
            assert!(error.contains("порт") || error.contains("Порт"), "{error}");
            if bad != 0 {
                assert!(error.contains("Попробуйте"), "{error}");
            }
            let status = net.diagnostics_status(&token).await.unwrap();
            assert_eq!(status.config, previous.config);
            assert_eq!(status.page_url, previous.page_url);
            assert_eq!(address(port, "/").await.status(), StatusCode::OK);
        }
        let next = spare_listener().await.local_addr().unwrap().port();
        let replaced = DiagnosticConfig {
            port: next,
            receive: false,
            ..config
        };
        std::fs::create_dir(data.join(FILE)).unwrap();
        assert!(net.configure_diagnostics(&token, replaced).await.is_err());
        assert!(closed(next).await);
        let status = net.diagnostics_status(&token).await.unwrap();
        assert_eq!(status.config, config);
        assert_eq!(address(port, "/").await.status(), StatusCode::OK);
        assert!(
            offer(net.state.lock().await.host.as_ref().unwrap())
                .await
                .valid()
        );
        std::fs::remove_dir(data.join(FILE)).unwrap();
        let status = net.configure_diagnostics(&token, replaced).await.unwrap();
        assert_eq!(status.page_url, Some(format!("http://{LAN}:{next}/")));
        assert!(closed(port).await);
        net.stop().await;
        assert!(closed(next).await);
        assert!(closed(mobile).await);
    }
}

#[tokio::test]
async fn address_and_mask_alone_do_not_authorize_an_adapter_on_restart() {
    let old: Adapter = serde_json::from_value(serde_json::json!({"ip":LAN, "mask":MASK})).unwrap();
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let token = admin(&core).await;
        let net = Network::start(
            dir.path(),
            dir.path(),
            Some(core.clone()),
            Settings::default(),
        )
        .await;
        let host = new_host(&core, dir.path()).await;
        let port = spare_listener().await.local_addr().unwrap().port();
        let saved = DiagnosticConfig {
            adapter: Some(old),
            port,
            ..host.diagnostic_defaults(true)
        };
        attach(&net, host, saved).await;
        let status = net.diagnostics_status(&token).await.unwrap();
        assert!(status.page_url.is_none() && status.receive_address.is_none());
        assert!(status.problem.is_some() && closed(port).await);
        net.stop().await;
    }
}

#[tokio::test]
async fn adapter_change_requires_confirmation_even_when_the_address_is_unchanged() {
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let token = admin(&core).await;
        let net = Network::start(data, data, Some(core.clone()), Settings::default()).await;
        let mut host = new_host(&core, data).await;
        host.distribution.test_network(&[ADAPTER, OTHER]);
        let port = spare_listener().await.local_addr().unwrap().port();
        let pending = DiagnosticConfig {
            port,
            ..host.diagnostic_defaults(true)
        };
        attach(&net, host, pending).await;
        let initial = net.diagnostics_status(&token).await.unwrap();
        assert_eq!(initial.adapters.len(), 2);
        assert!(initial.receive_address.is_none() && initial.page_url.is_none());
        assert!(initial.problem.is_some());
        assert!(closed(port).await);
        assert!(net.configure_diagnostics(&token, pending).await.is_err());
        let approved = DiagnosticConfig {
            adapter: Some(ADAPTER),
            ..pending
        };
        net.configure_diagnostics(&token, approved).await.unwrap();
        let changed_card = Adapter {
            interface_id: OTHER.interface_id,
            ..ADAPTER
        };
        for interfaces in [&[changed_card][..], &[ADAPTER, changed_card][..]] {
            net.state
                .lock()
                .await
                .host
                .as_mut()
                .unwrap()
                .distribution
                .test_network(interfaces);
            let invalid = net.diagnostics_status(&token).await.unwrap();
            assert!(invalid.page_url.is_none() && invalid.receive_address.is_none());
            assert!(invalid.problem.is_some() && closed(port).await);
            assert!(net.configure_diagnostics(&token, approved).await.is_err());
            if interfaces.len() > 1 {
                assert!(invalid.adapters.is_empty());
            }
            net.state
                .lock()
                .await
                .host
                .as_mut()
                .unwrap()
                .distribution
                .test_network(&[ADAPTER]);
            net.configure_diagnostics(&token, approved).await.unwrap();
        }
        let moved = Adapter {
            mask: Ipv4Addr::new(255, 255, 0, 0),
            ..ADAPTER
        };
        net.state
            .lock()
            .await
            .host
            .as_mut()
            .unwrap()
            .distribution
            .test_network(&[moved]);
        let invalid = net.diagnostics_status(&token).await.unwrap();
        assert!(invalid.page_url.is_none() && invalid.receive_address.is_none());
        assert!(invalid.problem.is_some());
        assert!(net.diagnostics_url(&token).await.is_err());
        assert!(closed(port).await);
        assert!(net.configure_diagnostics(&token, approved).await.is_err());
        let now = net
            .configure_diagnostics(
                &token,
                DiagnosticConfig {
                    adapter: Some(moved),
                    ..pending
                },
            )
            .await
            .unwrap();
        assert!(now.page_url.is_some() && now.receive_address.is_some());
        assert_eq!(address(port, "/").await.status(), StatusCode::OK);
        net.stop().await;
    }
}

#[tokio::test]
async fn startup_failure_does_not_disable_main_host_and_permissions_are_rechecked() {
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let token = admin(&core).await;
        let one = login_for_update(&core, "настройки", &[Permission::SettingsManage]).await;
        let other = login_for_update(&core, "права", &[Permission::UsersManage]).await;
        let net = Network::start(data, data, Some(core.clone()), Settings::default()).await;
        assert!(net.diagnostics_status(&token).await.is_err());
        let host = new_host(&core, data).await;
        let busy = spare_listener().await;
        let port = busy.local_addr().unwrap().port();
        let config = DiagnosticConfig {
            port,
            ..host.diagnostic_defaults(true)
        };
        attach(&net, host, config).await;
        let before = net.diagnostics_status(&token).await.unwrap();
        assert!(before.page_url.is_none() && before.problem.is_some());
        assert!(before.receive_address.is_some());
        assert!(
            offer(net.state.lock().await.host.as_ref().unwrap())
                .await
                .valid()
        );
        drop(busy);
        let source = data.join("источник.zip");
        diagnostics_page::source(data);
        for who in [&*one, &*other, ""] {
            assert!(net.diagnostics_status(who).await.is_err());
            assert!(net.configure_diagnostics(who, config).await.is_err());
            assert!(
                net.install_diagnostic_file(who, source.clone())
                    .await
                    .is_err()
            );
            assert!(net.diagnostics_url(who).await.is_err());
        }
        let guard = net.change_mode().unwrap();
        assert!(net.configure_diagnostics(&token, config).await.is_err());
        assert!(
            net.install_diagnostic_file(&token, source.clone())
                .await
                .is_err()
        );
        drop(guard);
        assert!(closed(port).await);
        assert!(
            net.diagnostics_status(&token)
                .await
                .unwrap()
                .package
                .is_none()
        );
        let on = net.configure_diagnostics(&token, config).await.unwrap();
        assert!(on.page_url.is_some() && on.problem.is_none());
        assert!(net.diagnostics_url(&one).await.is_err());
        let client = Network::start(data, data, None, Settings::default()).await;
        assert!(client.diagnostics_status(&token).await.is_err());
        assert!(client.configure_diagnostics(&token, config).await.is_err());
        assert!(
            client
                .install_diagnostic_file(&token, source)
                .await
                .is_err()
        );
        assert!(client.diagnostics_url(&token).await.is_err());
        net.stop().await;
    }
}

#[tokio::test]
async fn first_upgrade_pins_the_adapter_once_and_recovers_when_settings_are_read_only() {
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let token = admin(&core).await;
        let net = Network::start(data, data, Some(core.clone()), Settings::default()).await;

        let mut previous = new_host(&core, data).await;
        let mut legacy = Settings {
            host: Some(previous.port),
            ..Default::default()
        };
        std::fs::create_dir(data.join(FILE)).unwrap();
        previous.restore_diagnostics(&mut legacy, data).await;
        {
            let mut state = net.state.lock().await;
            state.settings = legacy;
            state.host = Some(previous);
        }
        let status = net.diagnostics_status(&token).await.unwrap();
        assert_eq!(status.config.adapter, Some(ADAPTER));
        assert!(
            status
                .problem
                .as_deref()
                .is_some_and(|p| p.contains("сохранить"))
        );
        assert!(status.page_url.is_none() && status.receive_address.is_none());
        assert_eq!(net.update_mode().await, UpdateMode::Host);
        net.stop().await;
        std::fs::remove_dir(data.join(FILE)).unwrap();

        let mut host = new_host(&core, data).await;
        let mut old = Settings {
            host: Some(host.port),
            ..Default::default()
        };
        old.save(data).unwrap();
        host.restore_diagnostics(&mut old, data).await;
        let saved = Settings::read(data).unwrap().diagnostics.unwrap();
        assert!(saved.share && !saved.receive);
        assert_eq!(saved.adapter, Some(ADAPTER));
        assert_eq!(saved.port, 37410);
        host.stop().await;

        let mut next = new_host(&core, data).await;
        next.distribution.test_network(&[OTHER]);
        let mut restored = Settings::read(data).unwrap();
        next.restore_diagnostics(&mut restored, data).await;
        {
            let mut state = net.state.lock().await;
            state.settings = restored;
            state.host = Some(next);
        }
        let status = net.diagnostics_status(&token).await.unwrap();
        assert!(status.problem.is_some() && status.page_url.is_none());
        assert_eq!(status.config, saved);
        net.stop().await;
    }
}

#[tokio::test]
async fn workstation_and_running_host_use_the_local_kit_without_network_changes() {
    use crate::network::diagnostics::package::fixtures::{FIRST, FIRST_ZIP, KEY};
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let workstation = Network::start(data, data, None, Settings::default()).await;
        let builtin = option_env!("MW_DIAGNOSTICS_ZIP").map(|path| std::fs::read(path).unwrap());
        assert_eq!(
            workstation.kit.current().map(|kit| kit.bytes().to_vec()),
            builtin
        );
        assert!(workstation.state.lock().await.host.is_none());
        assert!(!data.join(FILE).exists());
        drop(workstation);

        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let token = admin(&core).await;
        let net = Network::start(data, data, Some(core.clone()), Settings::default()).await;
        let mut host = Host::start_with_catalog(&core, data, data, 0, true, net.kit.clone())
            .await
            .unwrap();
        host.distribution.test_network(&[ADAPTER]);
        let port = spare_listener().await.local_addr().unwrap().port();
        let config = DiagnosticConfig {
            port,
            ..host.diagnostic_defaults(true)
        };
        attach(&net, host, config).await;
        let before = net.diagnostics_status(&token).await.unwrap();
        let fallback = net.kit.current();
        if let Some(original) = builtin {
            assert_eq!(
                address(port, DOWNLOAD).await.bytes().await.unwrap(),
                original
            );
        } else {
            assert_eq!(
                address(port, DOWNLOAD).await.status(),
                StatusCode::NOT_FOUND
            );
        }

        let next = STANDARD.decode(FIRST_ZIP).unwrap();
        let expected = &next;
        let fetch = |url: String, limit: u64, _| async move {
            match url.as_str() {
                "https://github.com/Scryptor/MyWork2/releases/latest/download/diagnostics.json" => {
                    assert!(limit <= 16384);
                    Ok(FIRST.as_bytes().to_vec())
                }
                "https://github.com/Scryptor/MyWork2/releases/download/v3.0.1/MyWorkDiagnostics-0.2.1-win-x64-trial.zip" =>
                {
                    assert_eq!(limit, expected.len() as u64);
                    Ok(expected.to_vec())
                }
                _ => panic!("Неожиданный адрес {url}"),
            }
        };
        net.kit.refresh(data.into(), KEY, fetch).await.unwrap();
        let shown = net.diagnostics_status(&token).await.unwrap();
        assert_eq!(shown.package.unwrap().version, "0.2.1");
        assert_eq!(shown.config, config);
        assert_eq!(shown.page_url, before.page_url);
        assert_eq!(shown.receive_address, before.receive_address);
        assert_eq!(address(port, DOWNLOAD).await.bytes().await.unwrap(), next);
        let restored = Catalog::restore(data, fallback, KEY).current().unwrap();
        assert_eq!(restored.bytes(), next);
        if let Some(original) = option_env!("MW_DIAGNOSTICS_ZIP") {
            assert!(
                net.install_diagnostic_file(&token, original.into())
                    .await
                    .is_err()
            );
        }
        let same = net
            .kit
            .refresh(data.into(), KEY, |url, _, _| async move {
                assert!(url.ends_with("/diagnostics.json"));
                Ok(FIRST.as_bytes().to_vec())
            })
            .await
            .unwrap();
        assert_eq!(same.version, "0.2.1");
        assert!(
            net.kit
                .refresh(data.into(), KEY, |_, _, _| async {
                    Err("Нет сети".into())
                })
                .await
                .is_err()
        );
        assert_eq!(address(port, DOWNLOAD).await.bytes().await.unwrap(), next);
        assert!(!data.join(FILE).exists());
        net.stop().await;
    }
}

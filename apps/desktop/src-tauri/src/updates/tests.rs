use super::*;
use serde_json::json;

#[tokio::test]
async fn slow_package_download_is_limited_only_by_stalls() {
    use axum::{Router, body::Body};
    use futures_util::{StreamExt, stream};
    use std::time::Duration;

    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
    let silence = Duration::from_millis(200);
    let client = reqwest::Client::builder()
        .no_proxy()
        .read_timeout(silence)
        .build()
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new().fallback(|uri: axum::http::Uri| async move {
        let block = || Ok::<_, std::io::Error>("x");
        if uri.path() == "/paused" {
            return Body::from_stream(stream::iter([block()]).chain(stream::pending()));
        }
        Body::from_stream(stream::iter(0..10).then(move |_| async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            block()
        }))
    });
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let package = github::get(&client, &base, 10, None, |_| {}).await.unwrap();
    assert_eq!(package, b"xxxxxxxxxx");
    assert!(
        github::get(&client, &base, 10, Some(silence), |_| {})
            .await
            .is_err()
    );
    let paused = format!("{base}/paused");
    assert!(
        tokio::time::timeout(
            Duration::from_secs(3),
            github::get(&client, &paused, 10, None, |_| {})
        )
        .await
        .unwrap()
        .is_err()
    );
    server.abort();
}

fn entry(tag: &str, preview: bool) -> serde_json::Value {
    json!({"tag_name": tag, "prerelease": preview, "draft": false, "body": "## Что нового\n- Печать",
           "assets": [{"name": "latest.json"}]})
}

#[test]
fn channels_are_opt_in_and_never_downgrade() {
    let releases = json!([
        entry("v0.1.3-beta.1", true),
        entry("v0.1.2", false),
        entry("v0.1.0", false)
    ]);
    let pick = |current: &str, preview| {
        github::select(&releases, current, preview)
            .unwrap()
            .map(|r| r.version)
    };
    assert_eq!(pick("0.0.8+6", false).as_deref(), Some("0.1.2"));
    assert_eq!(pick("0.1.2", true).as_deref(), Some("0.1.3-beta.1"));
    assert_eq!(pick("0.1.3-beta.1", false), None);
    assert_eq!(pick("0.1.2", false), None);
}

#[test]
fn ignore_draft_legacy_incomplete_and_mislabeled_builds() {
    let mut draft = entry("v0.1.2", false);
    draft["draft"] = json!(true);
    let mut incomplete = entry("v0.1.3", false);
    incomplete["assets"] = json!([]);
    for r in [
        draft,
        incomplete,
        entry("v0.0.8.6", true),
        entry("v0.1.4-beta.2", false),
        entry("v0.1.0+99", false),
        entry("v1.0.0", true),
    ] {
        let releases = json!([r]);
        for preview in [false, true] {
            assert!(
                github::select(&releases, "0.0.8+6", preview)
                    .unwrap()
                    .is_none(),
                "{releases} (preview={preview})"
            );
        }
    }
}

#[test]
fn package_is_bound_to_the_tag_and_project() {
    let base = "https://github.com/Scryptor/MyWork2/releases/download/v0.1.0/";
    assert!(github::valid_asset(
        &format!("{base}MyWork-setup.exe"),
        "0.1.0"
    ));
    for suffix in [
        "",
        "../elsewhere",
        "%2fother",
        "test.exe?x",
        "test.exe#z",
        "..",
        "a/b",
    ] {
        assert!(!github::valid_asset(&format!("{base}{suffix}"), "0.1.0"));
    }
    assert!(!github::valid_asset(&format!("{base}file.exe"), "0.2.0"));
    assert!(!github::valid_asset("https://example.org/app.exe", "0.1.0"));
}

fn manifest() -> serde_json::Value {
    json!({"version":"0.1.0", "notes":"## Изменения\n- Исправления", "platforms":{
        "windows-x86_64":{"url":"https://github.com/Scryptor/MyWork2/releases/download/v0.1.0/MyWork.exe","signature":"SGVsbG8=","size":128}
    }})
}

#[test]
fn offer_uses_only_manifest_notes() {
    let pick = github::select(&json!([entry("v0.1.0", false)]), "0.0.8+6", false)
        .unwrap()
        .unwrap();
    let check = |m| github::package(&pick, m, "windows-x86_64");
    assert_eq!(
        check(manifest()).unwrap().release.notes,
        "## Изменения\n- Исправления"
    );
    let mut missing = manifest();
    missing.as_object_mut().unwrap().remove("notes");
    assert!(check(missing).unwrap().release.notes.is_empty());
    let mut oversized = manifest();
    oversized["notes"] = json!("я".repeat(128 * 1024 + 1));
    assert!(check(oversized).is_err());
}

#[test]
fn release_description_does_not_limit_the_update_offer() {
    let mut description = entry("v0.1.0", false);
    description["body"] = json!("я".repeat(128 * 1024 + 1));
    let pick = github::select(&json!([description]), "0.0.8+6", false)
        .unwrap()
        .unwrap();
    assert!(pick.notes.is_empty());
}

#[test]
fn reject_mismatched_metadata() {
    let pick = github::select(&json!([entry("v0.1.0", false)]), "0.0.8+6", false)
        .unwrap()
        .unwrap();
    let check = |m| github::package(&pick, m, "windows-x86_64");
    assert_eq!(check(manifest()).unwrap().release.size, Some(128));
    for (key, value) in [
        ("signature", json!("")),
        ("size", json!(0)),
        ("size", json!(1_000_000_000)),
        ("url", json!("file:///tmp/test.exe")),
    ] {
        let mut bad = manifest();
        bad["platforms"]["windows-x86_64"][key] = value;
        assert!(check(bad).is_err());
    }
    let mut bad = manifest();
    bad["version"] = json!("0.0.9");
    assert!(check(bad).is_err());
    assert!(github::package(&pick, manifest(), "darwin-aarch64").is_err());
}

#[test]
fn only_follow_github_asset_redirects() {
    let allowed = |s: &str| github::accept_redirect(&s.parse().unwrap());
    assert!(allowed(
        "https://release-assets.githubusercontent.com/github-production-release-asset/a"
    ));
    assert!(!allowed("http://github.com/test"));
    assert!(!allowed("https://github.com@elsewhere.com/test"));
    assert!(!allowed("https://github.com:8001/test"));
    assert!(!allowed("https://github.com.evil.example/test"));
}

#[test]
fn signed_bytes_are_bound_to_the_announced_version() {
    // Только открытый ключ одноразовой пары и подпись строки tauri signer --app-version 99.1.1.
    const PUBLIC: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDk3RThEQUVCNjQ3RDJBQzgKUldUSUtuMWs2OXJvbC95YmNzUDllR2JXWVhXVlUrLzBOMXdvTFNmZTI3bnkxK2s2emZyRFNsZncK";
    const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVUSUtuMWs2OXJvbHlsNFkwN2toNXE4cW1GRnlPeDYvWXlWeTFUN3c2bEdXeUtnNjA2VTdGK3R3aWtzWngvbmIzUWF4NjZJQmtVcEpkTW52RTAwU2h0bGxneU1GL0YvTVFJPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3MDkyOTY0CWZpbGU6c2FtcGxlCXZlcnNpb246OTkuMS4xCkJFYURMaVNSa2YxcEZtT1dCUEdScWZCTlhScUlRNVA0RkEvRExibDdSdFZKaFR2V3FnenBjZjltenJyaTlyZlF4cmJiRnI2RlZIbFZSVUpCRWFVeUNRPT0K";
    let app = updater_app(PUBLIC);
    let update = |version: &str| {
        let r = github::select(
            &json!([entry(&format!("v{version}"), false)]),
            "0.1.0",
            false,
        )
        .unwrap()
        .unwrap();
        let data = json!({"version":version,"platforms":{"windows-x86_64":{
            "url":format!("https://github.com/Scryptor/MyWork2/releases/download/v{version}/test.exe"),
            "signature":SIGNATURE,"size":18
        }}});
        let p = github::package(&r, data, "windows-x86_64").unwrap();
        build_update(app.updater_builder(), &p, "windows-x86_64").unwrap()
    };
    assert!(update("99.1.1").verify(b"MyWork update test").is_ok());
    assert!(update("99.1.1").verify(b"MyWork update tesT").is_err());
    assert!(update("99.1.2").verify(b"MyWork update test").is_err());
}

#[test]
fn installation_receipt_announces_only_a_real_transition_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attempt.json");
    let mut r = github::select(&json!([entry("v0.1.2", false)]), "0.1.1", false)
        .unwrap()
        .unwrap();
    r.notes = "## Изменения из манифеста".into();
    receipt::save(&path, "0.1.1", &r).unwrap();
    let status = |current| receipt::status(&path, true, current, "");
    let (installed, interrupted) = status("0.1.1");
    assert!(installed.is_none());
    assert!(interrupted.is_some());
    receipt::save(&path, "0.1.1", &r).unwrap();
    let (installed, interrupted) = status("0.1.2");
    assert!(interrupted.is_none());
    assert_eq!(installed.unwrap().notes, r.notes);
    assert!(status("0.1.2").0.is_none());
    receipt::save(&path, "0.1.1", &r).unwrap();
    assert!(status("0.1.3").0.is_none());
}

#[test]
fn upgraded_app_prefers_bundled_notes_to_legacy_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attempt.json");
    let mut release = github::select(&json!([entry("v0.1.3", false)]), "0.1.2", false)
        .unwrap()
        .unwrap();
    release.notes = "# Скачать MyWork\n<details>Серверы</details>".into();
    let notes = "## Что нового\n- Папки заказов";
    receipt::save(&path, "0.1.2", &release).unwrap();
    let (installed, interrupted) = receipt::status(&path, true, "0.1.3", notes);
    assert!(interrupted.is_none());
    assert_eq!(installed.unwrap().notes, notes);
    assert!(receipt::status(&path, true, "0.1.3", notes).0.is_none());
}

#[tokio::test]
async fn exiting_version_leaves_the_update_receipt_for_the_new_process() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let path = dir.join("attempt.json");
    // На рабочем месте обновляем только программу, без базы и сетевых запросов.
    let settings = serde_json::from_value(json!({
        "peer": {"address":"127.0.0.1:1", "pin":"a".repeat(64)}
    }))
    .unwrap();
    let network = Network::start(dir, dir, None, settings).await;
    let release = github::select(&json!([entry("v0.1.3", false)]), "0.1.2", false)
        .unwrap()
        .unwrap();
    let old = Updates::new(true);
    let busy = old.installing();
    let guard = network
        .prepare_update("", UpdateMode::Client)
        .await
        .unwrap();
    receipt::save(&path, "0.1.2", &release).unwrap();
    *crate::locked(&old.committed) = Some(guard);
    drop(busy);
    assert!(!old.block_exit());
    let (installed, interrupted) = old.read_receipt(&path, "0.1.2", "");
    assert!(installed.is_none() && interrupted.is_none());
    let new = Updates::new(true);
    assert_eq!(
        new.read_receipt(&path, "0.1.3", "").0.unwrap().version,
        "0.1.3"
    );
}

#[test]
fn an_interrupted_update_does_not_announce_bundled_notes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attempt.json");
    let r = github::select(&json!([entry("v0.1.3", false)]), "0.1.2", false)
        .unwrap()
        .unwrap();
    receipt::save(&path, "0.1.2", &r).unwrap();
    let status = || receipt::status(&path, true, "0.1.2", "## Изменения");
    let (installed, interrupted) = status();
    assert!(installed.is_none() && interrupted.is_some());
    let (installed, interrupted) = status();
    assert!(installed.is_none() && interrupted.is_none());
}

#[test]
fn do_not_update_a_mounted_or_translocated_mac_or_portable_folder() {
    let ok = |path: &str| mac_bundle(Path::new(path)).is_some();
    assert!(ok("/Applications/MyWork.app/Contents/MacOS/mw-desktop"));
    assert!(ok(
        "/Users/test/Applications/MyWork.app/Contents/MacOS/mw-desktop"
    ));
    assert!(!ok("/Volumes/MyWork/MyWork.app/Contents/MacOS/mw-desktop"));
    assert!(!ok(
        "/private/var/folders/xx/AppTranslocation/123/d/MyWork.app/Contents/MacOS/mw-desktop"
    ));
    assert!(!ok("/tmp/mw-desktop"));
    assert!(!ok("Applications/MyWork.app/Contents/MacOS/mw-desktop"));
    assert!(!ok(
        "/Applications/MyWork.app/Contents/Resources/mw-desktop"
    ));
}

#[test]
fn repeated_check_keeps_verified_bytes_of_the_same_package() {
    fn package(version: &str, signature: &str) -> github::Package {
        let tag = format!("v{version}");
        let release = github::select(&json!([entry(&tag, false)]), "0.0.8+6", false)
            .unwrap()
            .unwrap();
        let mut data = manifest();
        data["version"] = json!(version);
        let asset = &mut data["platforms"]["windows-x86_64"];
        asset["url"] = json!(format!(
            "https://github.com/Scryptor/MyWork2/releases/download/{tag}/MyWork.exe"
        ));
        asset["signature"] = json!(signature);
        github::package(&release, data, "windows-x86_64").unwrap()
    }
    let old = || Offer {
        package: package("0.1.0", "SGVsbG8="),
        ready: Some(vec![7, 3, 1]),
    };
    let same = Offer::renew(Some(old()), package("0.1.0", "SGVsbG8="));
    assert_eq!(same.verified().unwrap(), [7, 3, 1]);
    for changed in [package("0.1.1", "SGVsbG8="), package("0.1.0", "VGVzdA==")] {
        assert!(Offer::renew(Some(old()), changed).verified().is_err());
    }
}

#[test]
fn cannot_install_an_unverified_or_superseded_offer() {
    let r = github::select(&json!([entry("v0.1.0", false)]), "0.0.8+6", false)
        .unwrap()
        .unwrap();
    let p = github::package(&r, manifest(), "windows-x86_64").unwrap();
    let offer = Offer::renew(None, p);
    assert!(offer.matches("0.1.0").is_ok());
    assert!(offer.matches("0.1.1").is_err());
    assert!(offer.verified().is_err());
}

#[test]
fn github_client_uses_the_installed_tls_provider() {
    assert!(github::client().is_ok());
}

#[test]
fn commands_do_not_overlap_and_progress_is_readable_while_locked() {
    let state = Updates::default();
    let task = state.task().unwrap();
    assert!(state.task().is_err());
    state.progress(16, Some(32));
    let progress = *crate::locked(&state.progress);
    assert_eq!((progress.received, progress.total), (16, Some(32)));
    assert!(!state.block_exit());
    {
        let _install = state.installing();
        assert!(state.block_exit());
    }
    assert!(!state.block_exit());
    drop(task);
    assert!(state.task().is_ok());
}

#[test]
fn manual_update_is_required_without_key_or_for_a_portable_installation() {
    assert!(manual_reason(false, false, true).is_some());
    assert!(manual_reason(true, true, true).is_some());
    assert!(manual_reason(true, false, false).is_some());
    assert!(manual_reason(true, false, true).is_none());
}

#[test]
fn preparing_a_manual_copy_does_not_claim_a_failed_installation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attempt.json");
    let r = github::select(&json!([entry("v0.1.2", false)]), "0.1.1", false)
        .unwrap()
        .unwrap();
    receipt::save(&path, "", &r).unwrap();
    let (installed, interrupted) = receipt::status(&path, true, "0.1.1", "");
    assert!(installed.is_none() && interrupted.is_none());
}

fn updater_app(public: &str) -> tauri::App<tauri::test::MockRuntime> {
    let mut context = tauri::test::mock_context(tauri::test::noop_assets());
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    context
        .config_mut()
        .plugins
        .0
        .insert("updater".into(), config["plugins"]["updater"].clone());
    tauri::test::mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().pubkey(public).build())
        .build(context)
        .unwrap()
}

#[cfg(target_os = "macos")]
#[test]
fn signed_macos_archive_replaces_only_the_test_bundle_after_verification() {
    // В архиве один текстовый файл MyWork.app/Contents/MacOS/MyWork со словом new.
    // Ключ одноразовый, исполняемую программу не запускаем.
    use base64::Engine;
    const ARCHIVE: &str = "H4sICO93HWsC/015V29yay5hcHAudGFyAO3NMQoCMRCF4TmKJzDRkPUA1sFii62DbLWQhCQi3n6HrcRaBNn/a97wXjHhNeW6HGMp5ppTn1NvJsT7bTRhW+QLrLp4v6X6TOXebu1PbhjOcrDyA4/WY9X3sk9pfgoAAAAAAAAAAAAAAAAA4P+sFmkpWgAoAAA=";
    const PUBLIC: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEIxMjA3RjhGQ0E3MzI1NjYKUldSbUpYUEtqMzhnc1RwOG9ENm1UbzhXZ2dHZHRGMmhuOVV0ZjJnT2NEUU93N3pnSVUySDR3bmMK";
    const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSbUpYUEtqMzhnc1R4OGlzQkZ5SlRxdWFSMXVBaDRJeXhPellvZFpVaDdWRFRBUld6NGlSclFZbUV6ZWNhNjhYUGEvUk1iSzhOdVI0NkhaS0xkMTdXMEdNbGh5UG1ZR0FjPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3MDkzMzU5CWZpbGU6TXlXb3JrLmFwcC50YXIuZ3oJdmVyc2lvbjo5OS4xLjEKdWFpZ1h6bzg4QmZqMEtPSFhacTRDaE5id051RUlqUTJUWUdyTTRDNWo1MVZZK0Z5bkk4RXd6MW9jdCtzWUp6RFd6SlBVY00vUFloNEVkWkw0YkJMQmc9PQo=";

    let temp = tempfile::tempdir().unwrap();
    let bundle = temp.path().join("Applications/MyWork.app");
    let file = bundle.join("Contents/MacOS/MyWork");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"old").unwrap();
    let data = temp.path().join("data");
    std::fs::write(&data, b"unchanged").unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(ARCHIVE)
        .unwrap();
    let r = github::select(&json!([entry("v99.1.1", false)]), "0.1.0", false)
        .unwrap()
        .unwrap();
    let target = target().unwrap();
    let m = json!({"version":"99.1.1","platforms":{(target.clone()):{
        "url":"https://github.com/Scryptor/MyWork2/releases/download/v99.1.1/MyWork.app.tar.gz",
        "signature":SIGNATURE,"size":bytes.len()
    }}});
    let p = github::package(&r, m, &target).unwrap();
    let app = updater_app(PUBLIC);
    let installer =
        build_update(app.updater_builder().executable_path(&file), &p, &target).unwrap();
    assert_eq!(mac_bundle(&file), Some(bundle.as_path()));
    assert_eq!(
        tauri_plugin_updater::extract_path_from_executable(&file).unwrap(),
        bundle
    );
    assert!(installer.install(&bytes[..bytes.len() - 1]).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"old");
    installer.install(&bytes).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"new");
    assert_eq!(std::fs::read(&data).unwrap(), b"unchanged");
}

#[tokio::test]
#[ignore = "Нужен доступ к публичному GitHub Releases. Проверка не скачивает установщики."]
async fn check_public_github_without_credentials() {
    let _ = github::check(env!("CARGO_PKG_VERSION"), true, &target().unwrap())
        .await
        .unwrap();
}

#[test]
fn previous_bundle_path_is_available_if_macos_cannot_restore_it() {
    let err = tauri_plugin_updater::Error::PreviousAppNotRestored(std::path::PathBuf::from(
        "/test/backup",
    ));
    assert!(install_message(&err).contains("/test/backup"));
}

#[test]
fn first_manual_upgrade_has_offline_notes_but_new_install_and_repeat_launch_do_not() {
    let temp = tempfile::tempdir().unwrap();
    let marker = temp.path().join("version");
    let show = |previous| receipt::bundled(&marker, previous, "0.1.0", "## Изменения");
    let r = show(true).unwrap();
    assert_eq!(r.notes, "## Изменения");
    assert_eq!(
        r.url,
        "https://github.com/Scryptor/MyWork2/releases/tag/v0.1.0"
    );
    assert!(show(true).is_none());
    let fresh = temp.path().join("fresh");
    for previous in [false, true] {
        assert!(receipt::bundled(&fresh, previous, "0.1.0", "Заметки").is_none());
    }
    assert!(receipt::bundled(&fresh, true, "0.1.1", "Заметки").is_some());
    assert!(receipt::bundled(&fresh, true, "0.1.2", "").is_none());
}

#[test]
fn stable_release_is_not_hidden_behind_many_previews() {
    let list = serde_json::Value::Array(
        (0..30)
            .map(|i| entry(&format!("v0.2.0-beta.{i}"), true))
            .collect(),
    );
    assert!(github::need_stable(&list, false));
    assert!(!github::need_stable(&list, true));
    assert!(!github::need_stable(&json!([]), false));
}

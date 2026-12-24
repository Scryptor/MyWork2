use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use fixtures::{CHANGED, FIRST, FIRST_ZIP, KEY, SECOND, SECOND_ZIP, WRONG_FILE, WRONG_VERSION};

#[test]
fn embedded_diagnostics_are_available_offline_even_with_damaged_manual_copy() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let Some(archive) = option_env!("MW_DIAGNOSTICS_ZIP") else {
        assert!(Catalog::load(data).current().is_none());
        return;
    };
    let expected = fs::read(archive).unwrap();
    for damaged in [false, true] {
        if damaged {
            fs::write(data.join(FILE), b"broken").unwrap();
        }
        let package = Catalog::load(data).current().unwrap();
        assert_eq!(package.info().version, "0.2.0");
        assert_eq!(package.bytes(), expected);
    }
}

fn kit() -> Package {
    let dir = tempfile::tempdir().unwrap();
    let catalog = Catalog::restore(dir.path(), None, KEY);
    catalog
        .install_update(
            dir.path(),
            Manifest::verify(FIRST.as_bytes(), KEY).unwrap(),
            STANDARD.decode(FIRST_ZIP).unwrap(),
        )
        .unwrap();
    catalog.current().unwrap()
}

fn exported_items(dir: &Path) -> usize {
    // macOS на томах FAT32 и exFAT добавляет метаданные AppleDouble.
    fs::read_dir(dir)
        .unwrap()
        .filter(|item| {
            let path = item.as_ref().unwrap().path();
            if cfg!(target_os = "macos")
                && let Some(original) = path
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .strip_prefix("._MyWorkDiagnostics")
                && dir.join(format!("MyWorkDiagnostics{original}")).exists()
            {
                return false;
            }
            true
        })
        .count()
}

#[test]
fn export_zip_and_unpack_never_overwrite_another_file_or_reports() {
    let package = kit();
    let usb = tempfile::tempdir().unwrap();
    let folder = package.export(usb.path(), true).unwrap();
    assert_eq!(folder, usb.path().join("MyWorkDiagnostics"));
    assert_eq!(
        fs::read(folder.join("MyWorkDiagnostics.exe")).unwrap(),
        b"test 1"
    );
    assert_eq!(
        fs::read(folder.join("components/sample.dll")).unwrap(),
        b"test 1"
    );
    let report = folder.join("check.mwdiag");
    fs::write(&report, b"saved").unwrap();
    assert!(package.export(usb.path(), true).is_err());
    assert_eq!(fs::read(&report).unwrap(), b"saved");

    let zip = package.export(usb.path(), false).unwrap();
    assert_eq!(
        zip,
        usb.path().join("MyWorkDiagnostics-0.2.1-win-x64-trial.zip")
    );
    assert_eq!(fs::read(&zip).unwrap(), STANDARD.decode(FIRST_ZIP).unwrap());
    fs::write(&zip, b"mine").unwrap();
    assert!(package.export(usb.path(), false).is_err());
    assert_eq!(fs::read(&zip).unwrap(), b"mine");
    assert_eq!(exported_items(usb.path()), 2);
}

#[cfg(unix)]
#[test]
fn export_never_follows_existing_destination_links() {
    use std::os::unix::fs::symlink;
    let usb = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    symlink(other.path(), usb.path().join("MyWorkDiagnostics")).unwrap();
    symlink(
        other.path().join("file"),
        usb.path().join("MyWorkDiagnostics-0.2.1-win-x64-trial.zip"),
    )
    .unwrap();
    assert!(kit().export(usb.path(), true).is_err());
    assert!(kit().export(usb.path(), false).is_err());
    assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
}

#[test]
fn extraction_rejects_unsafe_entries_or_damaged_content_without_leaving_partial_results() {
    use std::io::{Cursor, Write};
    use zip::write::{SimpleFileOptions, ZipWriter};
    let mut package = kit();
    let dir = tempfile::tempdir().unwrap();
    let usb = dir.path();
    for name in [
        "../outside",
        "/absolute",
        "Other/app.exe",
        "MyWorkDiagnostics/../outside",
        "MyWorkDiagnostics/./file",
        "MyWorkDiagnostics//nested",
        "MyWorkDiagnostics/link",
        "MyWorkDiagnostics/a\\b",
        "MyWorkDiagnostics/CON.txt",
        "MyWorkDiagnostics/file:ads",
        "MyWorkDiagnostics/file.",
        "MyWorkDiagnostics/myworkdiagnostics.exe",
        "MyWorkDiagnostics/corrupt",
        "MyWorkDiagnostics/excess",
        "MyWorkDiagnostics/components",
        "MyWorkDiagnostics/Components/File.dll/extra",
    ] {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        writer
            .start_file("MyWorkDiagnostics/MyWorkDiagnostics.exe", options)
            .unwrap();
        writer.write_all(b"first").unwrap();
        writer
            .start_file("MyWorkDiagnostics/components/file.dll", options)
            .unwrap();
        writer.write_all(b"component").unwrap();
        if name.ends_with("/link") {
            writer.add_symlink(name, "../outside", options).unwrap();
        } else {
            writer.start_file(name, options).unwrap();
            writer.write_all(b"last_file").unwrap();
        }
        let mut zip = writer.finish().unwrap().into_inner();
        if name.ends_with("/corrupt") {
            let at = zip.windows(9).position(|w| w == b"last_file").unwrap();
            zip[at] ^= 1;
        }
        if name.ends_with("/excess") {
            let central = zip.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
            zip[central + 24..central + 28].copy_from_slice(&0xf0000000u32.to_le_bytes());
        }
        package.bytes = zip.into();
        assert!(package.validate_archive().is_err(), "{name}");
        assert!(package.export(usb, true).is_err(), "{name}");
        assert_eq!(fs::read_dir(usb).unwrap().count(), 0, "{name}");
    }
}

#[test]
fn manifest_rejects_positional_envelope_even_with_a_valid_signature() {
    let source: serde_json::Value = serde_json::from_str(FIRST).unwrap();
    let array = serde_json::json!([source["payload"], source["signature"]]);
    assert!(Manifest::verify(format!(" \n{FIRST}").as_bytes(), KEY).is_ok());
    let duplicate = format!(r#"{{"payload":{},{}"#, source["payload"], &FIRST[1..]);
    assert!(Manifest::verify(duplicate.as_bytes(), KEY).is_err());
    assert!(Manifest::verify(format!(" \n{array}").as_bytes(), KEY).is_err());
}

#[test]
fn manifest_rejects_positional_payload_even_with_valid_fields() {
    let source: serde_json::Value = serde_json::from_str(FIRST).unwrap();
    let text = source["payload"].as_str().unwrap();
    let p: serde_json::Value = serde_json::from_str(text).unwrap();
    let array = serde_json::json!([
        p["kind"],
        p["version"],
        p["size"],
        p["sha256"],
        p["signed"],
        p["tag"],
        p["name"]
    ]);
    assert!(manifest::parse(&format!("\t{text}")).is_ok());
    let duplicate = format!(r#"{{"kind":{},{}"#, p["kind"], &text[1..]);
    assert!(manifest::parse(&duplicate).is_err());
    assert!(manifest::parse(&format!("\t{array}")).is_err());
}

#[test]
fn manifest_requires_the_exact_signature_file_version_schema_and_asset() {
    let signed = Manifest::verify(FIRST.as_bytes(), KEY).unwrap();
    assert_eq!(
        signed.url(),
        "https://github.com/Scryptor/MyWork2/releases/download/v3.0.1/MyWorkDiagnostics-0.2.1-win-x64-trial.zip"
    );
    for bad in [
        WRONG_VERSION,
        WRONG_FILE,
        "{}",
        FIRST.replace("0.2.1", "0.2.2").as_str(),
    ] {
        assert!(Manifest::verify(bad.as_bytes(), KEY).is_err());
    }
    assert!(Manifest::verify(FIRST.as_bytes(), "").is_err());
    let mut value: serde_json::Value = serde_json::from_str(FIRST).unwrap();
    value["url"] = "https://example.invalid".into();
    assert!(Manifest::verify(&serde_json::to_vec(&value).unwrap(), KEY).is_err());
    let payload: serde_json::Value =
        serde_json::from_str(value["payload"].as_str().unwrap()).unwrap();
    for (field, invalid) in [
        ("kind", "other".into()),
        ("version", "0.2.1-beta.1".into()),
        ("tag", "v3.0.1/../../".into()),
        ("tag", "v3.0.1+build".into()),
        (
            "name",
            "../MyWorkDiagnostics-0.2.1-win-x64-trial.zip".into(),
        ),
        ("size", 0.into()),
        ("size", u64::MAX.into()),
        ("sha256", "A".repeat(64).into()),
        ("sha256", "0".repeat(63).into()),
        ("signed", true.into()),
        ("extra", true.into()),
    ] {
        let mut bad = payload.clone();
        bad[field] = invalid;
        assert!(manifest::parse(&bad.to_string()).is_err(), "{field}");
    }
}

#[test]
fn signed_versions_recheck_on_restart_and_survive_failed_updates_and_rollback() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let catalog = Catalog::restore(data, None, KEY);
    let served = catalog.clone();
    let install = |signed: &str, bytes: Vec<u8>| {
        catalog.install_update(
            data,
            Manifest::verify(signed.as_bytes(), KEY).unwrap(),
            bytes,
        )
    };
    let first = STANDARD.decode(FIRST_ZIP).unwrap();
    let second = STANDARD.decode(SECOND_ZIP).unwrap();
    install(FIRST, first.clone()).unwrap();
    assert_eq!(served.current().unwrap().bytes(), first);
    assert!(
        !catalog
            .needs_update(&Manifest::verify(FIRST.as_bytes(), KEY).unwrap().info)
            .unwrap()
    );
    assert!(install(CHANGED, second.clone()).is_err());
    assert!(install(SECOND, first.clone()).is_err());
    assert!(install(SECOND, second[1..].to_vec()).is_err());
    let reload = || Catalog::restore(data, None, KEY).current().unwrap().bytes();
    assert_eq!(reload(), first);
    assert!(Catalog::restore(data, None, "").current().is_none());

    let manifest = data.join("pc-diagnostics-1.json");
    fs::create_dir(&manifest).unwrap();
    assert!(install(SECOND, second.clone()).is_err());
    assert_eq!(reload(), first);
    assert_eq!(served.current().unwrap().bytes(), first);
    fs::remove_dir(&manifest).unwrap();

    install(SECOND, second.clone()).unwrap();
    assert!(install(FIRST, first.clone()).is_err());
    assert_eq!(served.current().unwrap().bytes(), second);
    assert_eq!(reload(), second);
    fs::write(&manifest, SECOND.replace("v3.0.1", "v3.0.2")).unwrap();
    assert_eq!(reload(), first);
    fs::write(&manifest, SECOND).unwrap();
    assert_eq!(reload(), second);
    fs::write(data.join("pc-diagnostics-1.zip"), &first).unwrap();
    assert_eq!(reload(), first);
    let restored = Catalog::restore(data, None, KEY);
    assert!(
        restored
            .needs_update(&Manifest::verify(FIRST.as_bytes(), KEY).unwrap().info)
            .is_err()
    );
    restored
        .install_update(
            data,
            Manifest::verify(SECOND.as_bytes(), KEY).unwrap(),
            second.clone(),
        )
        .unwrap();
    assert_eq!(reload(), second);
}

#[test]
fn actual_bundle_extracts_program_components_and_notices_without_execution() {
    let Some(source) = option_env!("MW_DIAGNOSTICS_ZIP") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let package = Catalog::load(data).current().unwrap();
    let folder = package.export(data, true).unwrap();
    assert_eq!(
        fs::metadata(folder.join("MyWorkDiagnostics.exe"))
            .unwrap()
            .len(),
        5_420_032
    );
    for file in [
        "components/probe/ProbeHost.exe",
        "components/load-worker.exe",
        "notices/THIRD-PARTY.txt",
        "TRIAL.txt",
        "SHA256SUMS",
    ] {
        assert!(folder.join(file).is_file(), "{file}");
    }
    let zip = package.export(data, false).unwrap();
    assert_eq!(fs::read(zip).unwrap(), fs::read(source).unwrap());
}

#[test]
fn release_manifest_matches_approved_trial_and_forbids_republishing_other_bytes() {
    let payload = r#"{"kind":"mywork-diagnostics-v1","version":"0.2.0","size":41329608,"sha256":"f5bdc8e8d82fa156e04134c58f7933ca6251fc74b1d0957ca8056d0fdf732682","signed":false,"tag":"v3.0.1","name":"MyWorkDiagnostics-0.2.0-win-x64-trial.zip"}"#;
    let (release, _) = manifest::parse(payload).unwrap();
    assert_eq!(release, PackageInfo::trial());
    assert!(manifest::parse(&payload.replace("f5bdc8", "05bdc8")).is_err());
}

#[test]
fn parallel_exports_only_allow_one_writer_per_destination() {
    let source = kit();
    for unpack in [true, false] {
        let usb = tempfile::tempdir().unwrap();
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            let jobs = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        source.export(usb.path(), unpack)
                    })
                })
                .collect::<Vec<_>>();
            let results = jobs
                .into_iter()
                .map(|job| job.join().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
            let path = results.into_iter().find_map(Result::ok).unwrap();
            if unpack {
                assert_eq!(
                    fs::read(path.join("MyWorkDiagnostics.exe")).unwrap(),
                    b"test 1"
                );
            } else {
                assert_eq!(fs::read(path).unwrap(), STANDARD.decode(FIRST_ZIP).unwrap());
            }
            assert_eq!(exported_items(usb.path()), 1);
        });
    }
}

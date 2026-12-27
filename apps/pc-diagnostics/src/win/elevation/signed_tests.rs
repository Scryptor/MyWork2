//! Полный синтетический комплект. Издатель подставляется только здесь.
//! Вместо реального повышения прав считаем вызовы проверенного запуска.
use super::*;
use std::collections::BTreeMap;

const ENTRY: &str = "MyWorkDiagnostics.exe";
const PROBE_DIR: &str = "components/probe/";
const WORKER: &str = "components/load-worker.exe";
const LOADER: &str = "components/probe-bootstrap.exe";
const NOTICE: &str = "notices/THIRD-PARTY.txt";
const PUBLISHER: [u8; 32] = [0x22; 32];

fn hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|n| format!("{n:02x}"))
        .collect()
}

fn manifest<'a>(files: impl Iterator<Item = (&'a str, &'a [u8])>) -> String {
    files
        .map(|(path, bytes)| format!("{}  {path}\n", hex(bytes)))
        .collect()
}

fn run(root: &Path, files: &BTreeMap<String, Vec<u8>>, pins: Pins<'_>, foreign: &str) -> usize {
    let sums = manifest(
        files
            .iter()
            .map(|(path, bytes)| (path.as_str(), bytes.as_slice())),
    );
    fs::write(root.join("SHA256SUMS"), sums).unwrap();
    let mut launches = 0;
    let result = verify_then_launch(
        &root.join(ENTRY),
        pins,
        |path, _| {
            Some(if path.ends_with(foreign) {
                [0x66; 32]
            } else {
                PUBLISHER
            })
        },
        |package| {
            assert_eq!(package.path, root.join(LOADER));
            assert!(fs::remove_file(root.join("components/probe/hostfxr.dll")).is_err());
            launches += 1;
            Ok(())
        },
    );
    assert_eq!(result.is_ok(), launches == 1);
    launches
}

#[test]
fn signed_launch_requires_the_complete_pinned_package_even_with_rewritten_sums() {
    let dir = tempfile::tempdir().unwrap();
    // TEMP может содержать короткое имя каталога. Готовим файлы по полному пути,
    // который затем проходит те же проверки, что и каталог установленной программы.
    let path = dir.path().canonicalize().unwrap();
    let root = local_path(&path).expect("Комплекту нужен локальный каталог Windows");
    fs::create_dir_all(root.join(PROBE_DIR)).unwrap();
    fs::create_dir(root.join("notices")).unwrap();
    let mut files = BTreeMap::new();
    for name in PROBE_FILES.lines() {
        files.insert(format!("{PROBE_DIR}{name}"), name.as_bytes().to_vec());
    }
    for path in [ENTRY, WORKER, LOADER, NOTICE] {
        files.insert(path.to_owned(), path.as_bytes().to_vec());
    }
    assert_eq!(files.len(), 203);
    for (path, data) in &files {
        fs::write(root.join(path), data).unwrap();
    }
    let payload = manifest(files.iter().filter_map(|(path, data)| {
        path.strip_prefix(PROBE_DIR)
            .map(|name| (name, data.as_slice()))
    }));
    let layout = manifest(
        files
            .iter()
            .filter(|(path, _)| path.as_str() != ENTRY)
            .map(|(path, data)| (path.as_str(), data.as_slice())),
    );
    let pins = Pins {
        publisher: &"22".repeat(32),
        expected: &hex(payload.as_bytes()),
        bootstrap: &hex(&files[LOADER]),
        worker: &hex(&files[WORKER]),
        marker: &format!("MWDIAG-layout-v1={}", hex(layout.as_bytes())),
    };
    assert_eq!(run(&root, &files, pins, "none"), 1);
    for foreign in [ENTRY, PROBE, WORKER, LOADER] {
        assert_eq!(run(&root, &files, pins, foreign), 0, "{foreign}");
    }
    for path in [
        "components/probe/hostfxr.dll",
        "components/probe/ProbeHost.exe",
        "components/probe/ProbeHost.runtimeconfig.json",
        WORKER,
        LOADER,
        NOTICE,
    ] {
        let file = root.join(path);
        let original = files.insert(path.to_owned(), b"changed".to_vec()).unwrap();
        fs::write(&file, &files[path]).unwrap();
        assert_eq!(run(&root, &files, pins, "none"), 0, "{path}");
        fs::remove_file(&file).unwrap();
        files.remove(path);
        assert_eq!(run(&root, &files, pins, "none"), 0, "{path}");
        fs::write(&file, &original).unwrap();
        files.insert(path.to_owned(), original);
    }
    let extra = "components/probe/other.dll";
    files.insert(extra.to_owned(), b"extra".to_vec());
    fs::write(root.join(extra), &files[extra]).unwrap();
    assert_eq!(run(&root, &files, pins, "none"), 0);
}

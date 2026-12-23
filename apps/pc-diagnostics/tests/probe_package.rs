use pcd::package::{package_hash, pins_match};
use sha2::{Digest, Sha256};

#[test]
fn signer_and_every_dependency_must_match_the_build() {
    let signer = [0x65; 32];
    let mut files = vec![
        ("ProbeHost.exe".to_owned(), [1; 32]),
        ("ProbeHost.dll".to_owned(), [2; 32]),
        ("ProbeHost.runtimeconfig.json".to_owned(), [3; 32]),
    ];
    let hash = package_hash(&files).unwrap();
    let expected = format!(
        "{}  ProbeHost.dll\n{}  ProbeHost.exe\n{}  ProbeHost.runtimeconfig.json\n",
        "02".repeat(32),
        "01".repeat(32),
        "03".repeat(32)
    );
    let sha: [u8; 32] = Sha256::digest(expected).into();
    assert_eq!(hash, sha);
    let digest = hash.iter().map(|n| format!("{n:02x}")).collect::<String>();
    let pin = "65".repeat(32);
    let trusted = |files: &[(String, [u8; 32])]| {
        pins_match(
            Some(&pin),
            Some(&digest),
            signer,
            signer,
            package_hash(files).unwrap(),
        )
    };
    assert!(trusted(&files));
    files.reverse();
    assert!(trusted(&files));
    assert!(!trusted(&files[1..]));
    files[0].1[1] = 0;
    assert!(!trusted(&files));
    files[0].1[1] = 3;
    files.push(("Other.dll".into(), [8; 32]));
    assert!(!trusted(&files));
    for (a, b) in [([1; 32], signer), (signer, [2; 32]), ([1; 32], [1; 32])] {
        assert!(!pins_match(Some(&pin), Some(&digest), a, b, hash));
    }
    assert!(!pins_match(None, Some(&digest), signer, signer, hash));
    assert!(!pins_match(Some(&pin), None, signer, signer, hash));
    assert!(!pins_match(Some("!"), Some(&digest), signer, signer, hash));
}

#[test]
fn helper_names_are_canonical_and_have_only_one_spelling() {
    let mut files = vec![
        ("ProbeHost.exe".into(), [1; 32]),
        ("ProbeHost.dll".into(), [2; 32]),
    ];
    for name in [
        "../Other.dll",
        "s:a",
        "ProbeHost.DLL",
        "x.ps1",
        "A.exe",
        "\\x.dll",
        "y .dll",
        "x.dll.",
        "",
        "a\n.dll",
    ] {
        files.push((name.into(), [3; 32]));
        assert!(package_hash(&files).is_none(), "{name}");
        files.pop();
    }
    assert!(package_hash(&files[1..]).is_none());
}

#[test]
fn managed_runtime_dump_tool_is_an_inert_pinned_dependency() {
    let mut files = vec![
        ("ProbeHost.exe".into(), [1; 32]),
        ("ProbeHost.dll".into(), [2; 32]),
    ];
    let only_probe = package_hash(&files).unwrap();
    files.push(("createdump.exe".into(), [3; 32]));
    let runtime = package_hash(&files).expect("Стандартная автономная публикация .NET");
    assert_ne!(runtime, only_probe);
    files[2].1 = [4; 32];
    assert_ne!(runtime, package_hash(&files).unwrap());
}

#[test]
fn signed_probe_is_exactly_the_portable_runtime() {
    use pcd::package::{PROBE_FILES, probe_hash};
    let mut files: Vec<_> = PROBE_FILES
        .lines()
        .map(|name| (name.to_owned(), [1; 32]))
        .collect();
    assert_eq!(files.len(), 199);
    let digest = package_hash(&files).unwrap();
    assert_eq!(probe_hash(&files), Some(digest));
    files.reverse();
    assert_eq!(probe_hash(&files), Some(digest));
    files.retain(|(name, _)| name != "hostfxr.dll");
    assert_eq!(probe_hash(&files), None);
    for other in ["HOSTFXR.dll", "unknown.dll", "hostfxr.dll:alias", "NUL.dll"] {
        files.push((other.to_owned(), [1; 32]));
        assert_eq!(probe_hash(&files), None);
        files.pop();
    }
}

#[test]
fn native_bootstrap_only_accepts_a_session_and_owner_pid() {
    use pcd::package::BootstrapStart;
    let id = "11b66a62-d823-4097-8132-263c4150d180";
    let args = BootstrapStart::parse([id, "4242"]).unwrap();
    assert_eq!(args.session.to_string(), id);
    assert_eq!(args.owner, 4242);
    for malformed in [
        "",
        "-1",
        "0",
        "42 ",
        "042",
        "+1",
        "4294967296",
        "--read",
        "a.exe",
    ] {
        assert!(BootstrapStart::parse([id, malformed]).is_none());
    }
    assert!(BootstrapStart::parse([id, "42", "test"]).is_none());
    assert!(BootstrapStart::parse([id]).is_none());
    assert!(BootstrapStart::parse(["00000000-0000-0000-0000-000000000000", "42"]).is_none());
    assert!(BootstrapStart::parse(["11b66a62-d823-4097-0132-263c4150d180", "42"]).is_none());
}

#[test]
fn replacing_a_native_image_or_notice_invalidates_the_signed_layout() {
    use pcd::package::{PROBE_FILES, layout_matches};
    use std::collections::BTreeMap;
    let mut paths = BTreeMap::new();
    let mut files = vec![];
    for name in PROBE_FILES.lines() {
        paths.insert(format!("components/probe/{name}"), 1);
        files.push((name.to_owned(), [1; 32]));
    }
    paths.insert("components/probe-bootstrap.exe".into(), 2);
    paths.insert("components/load-worker.exe".into(), 3);
    paths.insert("notices/THIRD-PARTY.txt".into(), 4);
    let mut text = String::new();
    for (name, value) in paths {
        text.push_str(&format!("{}  {name}\n", format!("{value:02x}").repeat(32)));
    }
    let hex: String = Sha256::digest(text)
        .iter()
        .map(|n| format!("{n:02x}"))
        .collect();
    let marker = format!("MWDIAG-layout-v1={hex}");
    let verify = |pin, boot, worker, notices| {
        layout_matches(pin, &files, [boot; 32], [worker; 32], [notices; 32])
    };
    assert!(verify(Some(&marker), 2, 3, 4));
    assert!(!verify(None, 2, 3, 4));
    assert!(!verify(Some("trial"), 2, 3, 4));
    assert!(!verify(Some(&marker), 5, 3, 4));
    assert!(!verify(Some(&marker), 2, 5, 4));
    assert!(!verify(Some(&marker), 2, 3, 5));
    // Пересчёт открытого манифеста после подмены любой зависимости
    // не меняет зафиксированный в окне отпечаток.
    for index in 0..files.len() {
        files[index].1 = [9; 32];
        assert!(
            !layout_matches(Some(&marker), &files, [2; 32], [3; 32], [4; 32]),
            "{}",
            files[index].0
        );
        files[index].1 = [1; 32];
    }
}

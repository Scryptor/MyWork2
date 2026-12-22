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

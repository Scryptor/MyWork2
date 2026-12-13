#![allow(clippy::unwrap_used)]
use super::super::identity::*;
use std::{net::Ipv4Addr, sync::Arc};
use tokio_rustls::rustls::{
    RootCertStore,
    client::{WebPkiServerVerifier, danger::ServerCertVerifier},
    pki_types::{CertificateDer, ServerName, UnixTime},
};

#[test]
fn renewal_preserves_trust_and_only_the_chosen_ip_is_valid() {
    let ip = Ipv4Addr::new(192, 0, 2, 8);
    let time = UnixTime::now();
    let ca = Authority::generate(time.as_secs() as i64).unwrap();
    let saved = serde_json::to_string(&ca).unwrap();
    let root = ca.der().unwrap();
    let request = || {
        rcgen::CertificateParams::default()
            .serialize_request(&rcgen::KeyPair::generate().unwrap())
            .unwrap()
    };
    let first = ca
        .issue(ip, time.as_secs() as i64, request().der())
        .unwrap();
    let mut invalid = request().der().to_vec();
    let last = invalid.len() - 1;
    invalid[last] ^= 1;
    assert!(ca.issue(ip, time.as_secs() as i64, &invalid).is_err());
    let ca: Authority = serde_json::from_str(&saved).unwrap();
    let next = ca
        .issue(ip, time.as_secs() as i64, request().der())
        .unwrap();
    assert_eq!(root, ca.der().unwrap());
    assert_ne!(first.der, next.der);
    let mut store = RootCertStore::empty();
    store.add(CertificateDer::from(root)).unwrap();
    let verifier = WebPkiServerVerifier::builder_with_provider(
        Arc::new(store),
        Arc::new(tokio_rustls::rustls::crypto::ring::default_provider()),
    )
    .build()
    .unwrap();
    for cert in [&first, &next] {
        let der = CertificateDer::from(cert.der.as_slice());
        verifier
            .verify_server_cert(&der, &[], &ServerName::from(ip), &[], time)
            .unwrap();
        assert!(
            verifier
                .verify_server_cert(&der, &[], &ServerName::from(Ipv4Addr::LOCALHOST), &[], time)
                .is_err()
        );
    }
}

#[test]
fn invitation_contains_no_secret_and_is_bound_to_a_single_installation() {
    let id = "ab".repeat(16);
    let pin = "DD".repeat(32);
    let address = "192.0.2.10:8443";
    let text = invite(&id, address, &pin).unwrap();
    let checked = invitation(&text).unwrap();
    assert_eq!(checked.install_id, id);
    assert_eq!(checked.root_sha256, pin);
    assert_eq!(checked.address(), address);
    assert!(invitation("MW1.e30").is_err());
    assert!(invitation(&"MW1.x".repeat(2000)).is_err());
    assert!(invite(&id, "localhost:22", &pin).is_err());
}

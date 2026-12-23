use super::*;
use crate::network::ports::{PortRequest, find_free};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU32, Ordering};

// Сокет в этих тестах нужно отпустить и привязать заново. Не берём для него
// временный порт ОС, который параллельный клиент может занять между вызовами.
pub(super) async fn spare_listener() -> TcpListener {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    for _ in 0..10_000 {
        let n = u64::from(NEXT.fetch_add(1, Ordering::Relaxed));
        let port = 10_000 + ((u64::from(std::process::id()) * 97 + n) % 10_000) as u16;
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Ok(listener) => return listener,
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => continue,
            Err(e) => panic!("Не удалось занять порт {port}: {e}"),
        }
    }
    panic!("Нет свободного порта в диапазоне 10000–19999");
}

#[cfg(unix)]
#[tokio::test]
async fn immediately_restarting_a_listener_after_a_connection_keeps_its_port() {
    use tokio::io::AsyncReadExt;
    let local = Ipv4Addr::LOCALHOST;
    let listener = spare_listener().await;
    let address = listener.local_addr().unwrap();
    let mut client = tokio::net::TcpStream::connect(address).await.unwrap();
    drop(listener.accept().await.unwrap());
    assert_eq!(client.read(&mut [0]).await.unwrap(), 0);
    drop(client);
    drop(listener);
    assert_eq!(
        find_free(local, address.port(), &[], None),
        Some(address.port())
    );
    assert!(TcpListener::bind(address).await.is_ok());
}

#[tokio::test]
async fn busy_port_suggests_only_an_available_distinct_alternative_and_releases_it() {
    let local = Ipv4Addr::LOCALHOST;
    let used = spare_listener().await;
    let occupied = used.local_addr().unwrap().port();
    let extra = spare_listener().await;
    let fallback = extra.local_addr().unwrap().port();
    drop(extra);
    assert_eq!(
        find_free(local, occupied, &[fallback], None),
        Some(fallback)
    );
    assert_eq!(
        find_free(local, fallback, &[occupied], None),
        Some(fallback)
    );
    assert_eq!(
        find_free(local, occupied, &[0, fallback], Some(fallback)),
        None
    );
    assert!(TcpListener::bind((local, fallback)).await.is_ok());
}

#[tokio::test]
async fn checking_ports_requires_host_management_rights_and_preserves_a_running_host() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let net = Network::start(
            data.path(),
            data.path(),
            Some(core.clone()),
            Settings::default(),
        )
        .await;
        let token = login_for_update(
            &core,
            "chief",
            &[Permission::SettingsManage, Permission::UsersManage],
        )
        .await;
        let denied = login_for_update(&core, "operator", &[Permission::SettingsManage]).await;
        let host = Host::start(&core, data.path(), data.path(), 0, true)
            .await
            .unwrap();
        let port = host.port;
        net.state.lock().await.host = Some(host);
        let request = |host| PortRequest { host, phone: None };
        assert!(net.port_check(&denied, request(port)).await.is_err());
        assert!(net.port_check(&token, request(0)).await.is_err());
        assert_eq!(
            net.port_check(&token, request(port)).await.unwrap().host,
            port
        );
        assert!(
            net.port_check(&token, request(if port == 8443 { 8444 } else { 8443 }))
                .await
                .is_err()
        );
        assert!(!data.path().join(FILE).exists());
        assert!(
            tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
                .await
                .is_ok()
        );
        net.stop().await;
    }
}

//! По умолчанию тест работает с маленьким учебным ZIP. На приёмке сюда
//! передаётся готовый архив Windows из отдельной сборки диагностики.
use super::{LAN, MASK};
use crate::network::diagnostics::{
    LocalAddress, Subnet,
    package::{Catalog, FILE, Package},
    page::{self, DOWNLOAD},
};
use axum::{Extension, http::StatusCode};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{
    fs,
    net::{Ipv4Addr, SocketAddr},
    path::Path,
};
use tokio::net::TcpListener;

const FIXTURE: &str = "UEsDBBQAAAAAAAAAIQBJUotJIAAAACAAAAANAAAAU3ludGhldGljLnR4dE15V29yayBkaWFnbm9zdGljcyBkb3dubG9hZCB0ZXN0UEsBAhQDFAAAAAAAAAAhAElSi0kgAAAAIAAAAA0AAAAAAAAAAAAAAIABAAAAAFN5bnRoZXRpYy50eHRQSwUGAAAAAAEAAQA7AAAASwAAAAAA";

pub(super) fn client() -> reqwest::Client {
    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

async fn serve(catalog: Catalog, subnet: Subnet) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let local = listener.local_addr().unwrap();
    let app = page::router(subnet, local.port(), catalog).layer(Extension(LocalAddress(local)));
    let task = tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    (format!("http://{local}"), task)
}

pub(super) fn source(data: &Path) -> Vec<u8> {
    let path = std::env::var_os("MW_TEST_DIAGNOSTICS_ZIP");
    let bytes = match path {
        Some(file) => {
            let bytes = fs::read(file).unwrap();
            assert!(bytes.len() > 10 * 1024 * 1024);
            bytes
        }
        None => STANDARD.decode(FIXTURE).unwrap(),
    };
    fs::write(data.join("источник.zip"), &bytes).unwrap();
    bytes
}

#[tokio::test]
async fn only_verified_bytes_survive_restart_and_failed_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let original = source(data);
    let digest = hex::encode(Sha256::digest(&original));
    let catalog = Catalog::restore(data, None, "");
    assert!(catalog.current().is_none());
    let (url, server) = serve(catalog.clone(), Subnet::isolated(LAN, MASK)).await;
    let client = client();
    let get = |path: &str| {
        client.get(format!("{url}{path}")).header(
            "Host",
            format!("{}:{}", LAN, url.rsplit_once(':').unwrap().1),
        )
    };
    let html = get("/").send().await.unwrap().text().await.unwrap();
    assert!(html.contains("Настройки") && html.contains("Выбрать ZIP") && !html.contains("<a "));
    assert_eq!(
        get(DOWNLOAD).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );

    catalog.replace(data, &data.join("источник.zip")).unwrap();
    let info = catalog.current().unwrap().info();
    assert_eq!(info.sha256, digest);
    assert_eq!(info.size, original.len() as u64);
    assert_eq!(info.version, "0.2.0");
    assert!(!info.signed);
    assert_eq!(
        Catalog::restore(data, None, "").current().unwrap().info(),
        info
    );

    let page = get("/").send().await.unwrap();
    assert_eq!(page.status(), StatusCode::OK);
    let headers = page.headers();
    assert!(
        headers["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("default-src 'none'")
    );
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(headers["cache-control"], "no-store");
    assert!(headers.get("access-control-allow-origin").is_none());
    let html = page.text().await.unwrap();
    for text in [
        "Windows 10",
        "Windows 11",
        "x64",
        ".NET",
        "Без цифровой подписи",
        "SHA-256",
        &digest,
        DOWNLOAD,
        "0.2.0",
        "Скачать",
        "Пробная",
        "Пример отчёта",
    ] {
        assert!(html.contains(text), "{text}");
    }
    for text in ["<script", "<form", "https://", "{{", "источник.zip"] {
        assert!(!html.contains(text), "{text}");
    }
    assert_eq!(html.matches("<a ").count(), 1);
    let head = get(DOWNLOAD).build().unwrap();
    let mut head = head;
    *head.method_mut() = reqwest::Method::HEAD;
    let response = client.execute(head).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["content-length"],
        original.len().to_string()
    );
    assert!(response.bytes().await.unwrap().is_empty());

    let old = catalog.current().unwrap().info();
    let mut damaged = original.clone();
    damaged[75] ^= 1;
    assert!(Package::verify(damaged.clone()).is_err());
    fs::write(data.join("ошибка.zip"), &damaged).unwrap();
    assert!(catalog.replace(data, &data.join("ошибка.zip")).is_err());
    let active = catalog.current().unwrap().info();
    assert_eq!(active, old);
    assert_eq!(fs::read(data.join(FILE)).unwrap(), original);
    fs::write(data.join(FILE), damaged).unwrap();
    let after = Catalog::restore(data, None, "");
    assert!(after.current().is_none());
    assert!(after.problem().is_some());
    let response = get(DOWNLOAD).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "application/zip");
    assert_eq!(
        response.headers()["content-disposition"],
        "attachment; filename=\"MyWorkDiagnostics-0.2.0-win-x64-trial.zip\""
    );
    assert_eq!(response.headers()["cache-control"], "no-store");
    let download = response.bytes().await.unwrap();
    assert_eq!(download, original);
    server.abort();
}

#[tokio::test]
async fn strict_host_origin_adapter_and_two_exact_get_routes() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let catalog = Catalog::restore(data, None, "");
    fs::write(data.join("рабочие данные"), b"private").unwrap();
    fs::write(data.join("demo.zip"), STANDARD.decode(FIXTURE).unwrap()).unwrap();
    catalog.replace(data, &data.join("demo.zip")).unwrap();
    let (url, server) = serve(catalog.clone(), Subnet::isolated(LAN, MASK)).await;
    let host = format!("{}:{}", LAN, url.rsplit_once(':').unwrap().1);
    let client = client();
    for path in [
        "/api/v1/",
        "/pc-diagnostics/v1/offer",
        "/network.json",
        "/MyWorkDiagnostics.zip/",
        "/./?download",
        "/%2ftest",
        "/index.html",
        "/dir/",
        "/favicon.ico",
        "/?file=anything",
        "/MyWorkDiagnostics.zip?x=1",
    ] {
        let response = client
            .get(format!("{url}{path}"))
            .header("host", &host)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        assert!(response.bytes().await.unwrap().is_empty());
    }
    for path in ["/", DOWNLOAD] {
        let link = format!("{url}{path}");
        let get = || client.get(&link).header("host", &host);
        for bad in [
            client.get(&link),
            client.get(&link).header("host", "mywork.local"),
            client.get(&link).header("host", format!("{LAN}:8443")),
            get().header("origin", "http://example.invalid"),
            get().header("x-forwarded-for", LAN.to_string()),
            get().header("upgrade", "websocket"),
            get()
                .header("origin", format!("http://{host}"))
                .header("origin", format!("http://{host}")),
        ] {
            let response = bad.send().await.unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
        }
        for method in [
            reqwest::Method::POST,
            reqwest::Method::OPTIONS,
            reqwest::Method::DELETE,
        ] {
            let response = client
                .request(method, &link)
                .header("host", &host)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        }
    }
    server.abort();
    let other = crate::network::diagnostics::Adapter {
        ip: LAN,
        mask: MASK,
        interface_id: Some([1; 32]),
    };
    let (url, server) = serve(catalog, Subnet::find(LAN, &[other]).unwrap()).await;
    let response = client
        .get(format!("{url}/"))
        .header("host", format!("{LAN}:{}", url.rsplit_once(':').unwrap().1))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    server.abort();
}

#[test]
fn rejects_empty_nonregular_truncated_and_unrecognized_files_before_install() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let catalog = Catalog::restore(data, None, "");
    let bad = data.join("неизвестный.zip");
    for bytes in [vec![], vec![0; 155], vec![0; 156], vec![0; 157]] {
        fs::write(&bad, bytes).unwrap();
        assert!(catalog.replace(data, &bad).is_err());
    }
    let file = fs::File::create(&bad).unwrap();
    file.set_len(513 * 1024 * 1024).unwrap();
    drop(file);
    assert!(catalog.replace(data, &bad).is_err());
    assert!(catalog.replace(data, data).is_err());
    assert!(!data.join(FILE).exists());
    let archive = STANDARD.decode(FIXTURE).unwrap();
    fs::write(&bad, archive).unwrap();
    fs::create_dir(data.join(FILE)).unwrap();
    assert!(catalog.replace(data, &bad).is_err());
    assert!(catalog.current().is_none());
    assert!(data.join(FILE).is_dir());
}

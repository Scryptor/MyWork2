//! У страницы нет API, сессии, каталога файлов и доступа к базе.
use super::{
    LocalAddress, Subnet,
    package::{Catalog, Package, PackageInfo},
};
use crate::network::lan;
use axum::{
    Router,
    extract::{ConnectInfo, Request},
    http::{Method, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use std::net::SocketAddr;

pub const DOWNLOAD: &str = "/MyWorkDiagnostics.zip";

fn filename(info: PackageInfo) -> String {
    let suffix = if info.signed { "" } else { "-trial" };
    format!("MyWorkDiagnostics-{}-win-x64{suffix}.zip", info.version)
}

fn description(package: Option<Package>) -> Response {
    let details = match package {
        None => include_str!("unavailable.html").to_owned(),
        Some(package) => {
            let info = package.info();
            let size = format!("{:.1}", info.size as f64 / 1_000_000.0).replace('.', ",");
            let notice = if info.signed {
                "С цифровой подписью. Перед запуском проверьте издателя в свойствах файла."
            } else {
                "Пробная сборка. Без цифровой подписи и прав администратора. Нагрузочные тесты отключены."
            };
            include_str!("download.html")
                .replace("{{href}}", DOWNLOAD)
                .replace("{{version}}", info.version)
                .replace("{{filename}}", &filename(info))
                .replace("{{sha256}}", info.sha256)
                .replace("{{notice}}", notice)
                .replace("{{size}}", &size)
        }
    };
    Html(include_str!("page.html").replace("{{details}}", &details)).into_response()
}

fn download(package: Package) -> Response {
    let name = filename(package.info());
    (
        [
            (header::CONTENT_TYPE, "application/zip".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        package.bytes(),
    )
        .into_response()
}

fn answer(req: Request, subnet: Subnet, port: u16, catalog: &Catalog) -> Response {
    let Some(ConnectInfo(peer)) = req.extensions().get::<ConnectInfo<SocketAddr>>() else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let Some(LocalAddress(local)) = req.extensions().get::<LocalAddress>() else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if local.port() != port
        || subnet.sender(*local, *peer).is_none()
        || !subnet.current()
        || req.headers().contains_key(header::UPGRADE)
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !matches!(*req.method(), Method::GET | Method::HEAD) {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    if req.uri().query().is_some() {
        return StatusCode::NOT_FOUND.into_response();
    }
    match req.uri().path() {
        "/" => description(catalog.current()),
        DOWNLOAD => catalog
            .current()
            .map(download)
            .unwrap_or_else(|| StatusCode::NOT_FOUND.into_response()),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

pub fn router(subnet: Subnet, port: u16, catalog: Catalog) -> Router {
    let host = lan::authority(&subnet.ip.to_string(), port, false);
    const HEADERS: [(&str, &str); 5] = [
        (
            "content-security-policy",
            concat!(
                "default-src 'none'; style-src 'unsafe-inline'; ",
                "base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
            ),
        ),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("cache-control", "no-store"),
        ("cross-origin-resource-policy", "same-origin"),
    ];
    let router = Router::new().fallback(move |req: Request| {
        let response = answer(req, subnet, port, &catalog);
        async move { (HEADERS, response) }
    });
    lan::restrict(router, host, false, false)
}

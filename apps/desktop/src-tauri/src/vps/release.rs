//! Адрес файла вычисляется по версии исполняемой программы. Манифест не задаёт URL.
use crate::updates::{KEY, github};
use base64::{Engine, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::Write;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Bundle {
    format: u32,
    api: u32,
    platform: String,
    tag: String,
    name: String,
    pub sha256: String,
    pub size: u64,
    pub postgres: String,
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

impl Bundle {
    fn valid(&self, version: &str) -> bool {
        self.format == 1
            && self.api == mw_api::API_VERSION
            && self.platform == "linux/amd64"
            && self.tag == format!("v{version}")
            && self.name == format!("13-MyWork-Server_{version}_docker_amd64.tar.gz")
            && (1..=512 * 1024 * 1024).contains(&self.size)
            && digest(&self.sha256)
            && self
                .postgres
                .strip_prefix("postgres:17-bookworm@sha256:")
                .is_some_and(digest)
    }
}

fn verify(manifest: &serde_json::Value, version: &str, key: &str) -> Result<Bundle, String> {
    const BAD: &str = "bundle_invalid";
    if manifest["version"] != version {
        return Err(BAD.into());
    }
    let signed = &manifest["vps"];
    let decode = |raw: &str| {
        let bytes = STANDARD.decode(raw.trim()).map_err(|_| BAD)?;
        String::from_utf8(bytes).map_err(|_| BAD)
    };
    let public = PublicKey::decode(&decode(key)?).map_err(|_| BAD)?;
    let signature = signed["signature"]
        .as_str()
        .filter(|s| s.len() <= 8192)
        .ok_or(BAD)?;
    let signature = Signature::decode(&decode(signature)?).map_err(|_| BAD)?;
    let payload = signed["payload"]
        .as_str()
        .filter(|s| s.len() <= 4096)
        .ok_or(BAD)?;
    public
        .verify(payload.as_bytes(), &signature, false)
        .map_err(|_| BAD)?;
    let mut fields = signature.trusted_comment().split('\t');
    if !fields.clone().any(|f| f == "file:mywork-vps.json")
        || !fields.any(|f| f == format!("version:{version}"))
    {
        return Err(BAD.into());
    }
    let bundle: Bundle = serde_json::from_str(payload).map_err(|_| BAD)?;
    if !bundle.valid(version) {
        return Err(BAD.into());
    }
    Ok(bundle)
}

pub(super) async fn download(
    mut progress: impl FnMut(u64, u64),
) -> Result<(Bundle, tempfile::NamedTempFile), String> {
    if KEY.trim().is_empty() {
        return Err("outdated".into());
    }
    let version = mw_domain::product_version();
    let url = format!("https://github.com/Scryptor/MyWork2/releases/download/v{version}/");
    let client = github::client().map_err(|_| "retry")?;
    let manifest = github::json(&client, &format!("{url}latest.json"), 1024 * 1024)
        .await
        .map_err(|_| "retry")?;
    if manifest.get("vps").is_none() {
        return Err("outdated".into());
    }
    let bundle = verify(&manifest, version, KEY)?;
    let mut response = client
        .get(format!("{url}{}", bundle.name))
        .send()
        .await
        .map_err(|_| "retry")?;
    if response.status() != reqwest::StatusCode::OK {
        return Err("retry".into());
    }
    if response
        .content_length()
        .is_some_and(|len| len != bundle.size)
    {
        return Err("bundle_invalid".into());
    }
    let mut image = tempfile::NamedTempFile::new().map_err(|_| "no_space")?;
    let mut sha = Sha256::new();
    let mut total = 0;
    while let Some(bytes) = response.chunk().await.map_err(|_| "retry")? {
        total += bytes.len() as u64;
        if total > bundle.size {
            return Err("bundle_invalid".into());
        }
        sha.update(&bytes);
        image.write_all(&bytes).map_err(|_| "no_space")?;
        progress(total, bundle.size);
    }
    if total != bundle.size || hex::encode(sha.finalize()) != bundle.sha256 {
        return Err("bundle_invalid".into());
    }
    Ok((bundle, image))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Синтетическое описание и подпись одноразового ключа Tauri. Закрытый ключ не сохраняем.
    const VERSION: &str = "1.2.3";
    const PUBLIC: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEI0QzUxQjI4QjVCMTY2ODkKUldTSlpyRzFLQnZGdElwTzF5YVhuUWhzMlhHdWI3bGRkMXRYWkF5eERhbUxrRFJ1c3Q5NFYvT2IK";
    const PAYLOAD: &str = r#"{"format":1,"api":1,"platform":"linux/amd64","tag":"v1.2.3","name":"13-MyWork-Server_1.2.3_docker_amd64.tar.gz","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","size":5,"postgres":"postgres:17-bookworm@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}"#;
    const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTSlpyRzFLQnZGdEZoRkpxakFRNkRvM1U0aFVhR1ZkRUtHcFJlZGdtZnVobXlxRHRiVlAycnpNa2dPa0tNZTFGYlJKeWdMcmFHaWg2anU0dWtNa3B4S3VsYXhIeXpJTmd3PQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4MzYxNjUyCWZpbGU6bXl3b3JrLXZwcy5qc29uCXZlcnNpb246MS4yLjMKRjU5a00zcVhkL0ZDR0FiT2liaVNaSTdtbnRTcGlHYU8vZVRqR0R3dWNyTG85Tkx2RDZtaTJWWWFVT29KYllxZG9vOXFMRGVsc2hqdENzZlNCSVFoQ3c9PQo=";

    #[test]
    fn only_a_signed_bundle_for_the_selected_release_is_accepted() {
        let manifest =
            json!({"version": VERSION, "vps": {"payload": PAYLOAD, "signature": SIGNATURE}});
        let accepted = verify(&manifest, VERSION, PUBLIC).expect("Подписанный образ");
        assert_eq!(accepted.size, 5);
        assert_eq!(accepted.sha256, "a".repeat(64));
        let reject = |m, key| {
            assert_eq!(
                verify(&m, VERSION, key).err().as_deref(),
                Some("bundle_invalid")
            )
        };
        reject(manifest.clone(), "bad");
        let mut mismatch = manifest.clone();
        mismatch["version"] = json!("1.2.4");
        reject(mismatch, PUBLIC);
        for (field, value) in [
            ("signature", json!(null)),
            ("signature", json!("")),
            ("payload", json!(null)),
            // Пробел меняет подписанные байты, оставляя корректный JSON.
            ("payload", json!(format!("{PAYLOAD} "))),
        ] {
            let mut changed = manifest.clone();
            changed["vps"][field] = value;
            reject(changed, PUBLIC);
        }
    }

    #[test]
    fn rejects_wrong_bundle_fields_independently() {
        let valid: serde_json::Value = serde_json::from_str(PAYLOAD).expect("Описание образа");
        for (field, value) in [
            ("format", json!(2)),
            ("api", json!(mw_api::API_VERSION + 1)),
            ("platform", json!("linux/arm64")),
            ("tag", json!("v1.2.4")),
            ("name", json!("../image.tar.gz")),
            ("size", json!(0)),
            ("size", json!(512 * 1024 * 1024 + 1)),
            ("sha256", json!("a".repeat(63))),
            ("sha256", json!("g".repeat(64))),
            ("postgres", json!("postgres:latest")),
            ("postgres", json!("postgres:17-bookworm@sha256:abc")),
        ] {
            let mut changed = valid.clone();
            changed[field] = value;
            let bundle: Bundle = serde_json::from_value(changed).expect("Поля нужного типа");
            assert!(!bundle.valid(VERSION), "{field}");
        }
    }
}

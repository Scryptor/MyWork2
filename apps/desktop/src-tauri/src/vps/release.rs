//! Адрес файла вычисляется по версии исполняемой программы. Манифест не задаёт URL.
use crate::updates::{KEY, github};
use base64::{Engine, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::time::Duration;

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
        .timeout(Duration::from_secs(900))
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
    #[test]
    fn rejects_unsigned_bundle() {
        for manifest in [
            serde_json::json!({}),
            serde_json::json!({"vps":{"payload":"{}","signature":""}}),
        ] {
            assert!(verify(&manifest, "0.1.0", "bad").is_err());
        }
    }

    #[test]
    fn rejects_wrong_tag_digest_and_filename() {
        let version = "1.2.3";
        let mut data = Bundle {
            format: 1,
            api: mw_api::API_VERSION,
            platform: "linux/amd64".into(),
            tag: format!("v{version}"),
            name: format!("13-MyWork-Server_{version}_docker_amd64.tar.gz"),
            sha256: "a".repeat(64),
            size: 5,
            postgres: format!("postgres:17-bookworm@sha256:{}", "a".repeat(64)),
        };
        assert!(data.valid(version));
        assert!(!data.valid("1.2.4"));
        data.postgres = "postgres:latest".into();
        assert!(!data.valid(version));
        data.postgres = format!("postgres:17-bookworm@sha256:{}", "a".repeat(64));
        data.name = "../image.tar.gz".into();
        assert!(!data.valid(version));
    }
}

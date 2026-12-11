use base64::Engine;
use minisign_verify::{PublicKey, Signature};
use serde_json::Value;
use std::path::Path;

fn main() -> Result<(), String> {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    let [
        config_path,
        installer_path,
        signature_path,
        approved_version,
    ] = arguments.as_slice()
    else {
        return Err(
            "Usage: verify_updater_signature <trusted-tauri.conf.json> <installer> <signature> <approved-version>".into(),
        );
    };
    let config: Value = serde_json::from_str(
        &std::fs::read_to_string(config_path).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    let encoded_public_key = config
        .pointer("/plugins/updater/pubkey")
        .and_then(Value::as_str)
        .ok_or_else(|| "Tauri updater public key is missing".to_string())?;
    let decoded_public_key = base64::engine::general_purpose::STANDARD
        .decode(encoded_public_key)
        .map_err(|error| error.to_string())?;
    let public_key_text =
        std::str::from_utf8(&decoded_public_key).map_err(|error| error.to_string())?;
    let public_key = PublicKey::decode(public_key_text).map_err(|error| error.to_string())?;
    let encoded_signature =
        std::fs::read_to_string(Path::new(signature_path)).map_err(|error| error.to_string())?;
    let decoded_signature = base64::engine::general_purpose::STANDARD
        .decode(encoded_signature.trim())
        .map_err(|error| error.to_string())?;
    let signature_text =
        std::str::from_utf8(&decoded_signature).map_err(|error| error.to_string())?;
    let signature = Signature::decode(signature_text).map_err(|error| error.to_string())?;
    let installer = std::fs::read(installer_path).map_err(|error| error.to_string())?;
    public_key
        .verify(&installer, &signature, false)
        .map_err(|error| error.to_string())?;
    verify_signed_version(signature.trusted_comment(), approved_version)?;
    println!("Verified updater signature and version {approved_version}.");
    Ok(())
}

// Only examine the trusted comment after cryptographic verification.
fn verify_signed_version(comment: &str, approved: &str) -> Result<(), String> {
    let expected = semver::Version::parse(approved)
        .map_err(|_| "Invalid approved updater version".to_string())?;
    let mut versions = comment
        .split('\t')
        .filter_map(|field| field.strip_prefix("version:"));
    let actual = versions
        .next()
        .ok_or_else(|| "Missing signed updater version".to_string())?;
    if versions.next().is_some() {
        return Err("Duplicate signed updater version".into());
    }
    let actual =
        semver::Version::parse(actual).map_err(|_| "Invalid signed updater version".to_string())?;
    if actual != expected {
        return Err("Signed updater version does not match approval".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::verify_signed_version;

    #[test]
    fn signed_version_has_to_match_approval() {
        let approved = "1.2.18";
        assert!(
            verify_signed_version("timestamp:1\tfile:installer.exe\tversion:1.2.18", approved)
                .is_ok()
        );
        for comment in [
            "timestamp:1",
            "version:1.2.17",
            "version:1.2.18\tversion:1.2.18",
            "version:",
            "version:1.2.18+other",
        ] {
            assert!(verify_signed_version(comment, approved).is_err());
        }
    }
}

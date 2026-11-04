use std::path::Path;

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, PKCS_RSA_SHA256,
};
use rsa::RsaPrivateKey;
use rsa::pkcs8::{EncodePrivateKey, LineEnding};

const FILES: [&str; 3] = ["ca.pem", "server.pem", "server.key"];

pub fn ensure(dir: &Path) -> Result<(), String> {
    match FILES.iter().all(|file| dir.join(file).exists()) {
        true => Ok(()),
        false => generate(dir),
    }
}

pub fn generate(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("gagal membuat {}: {e}", dir.display()))?;
    let ca_key = rsa_key()?;
    let mut ca = CertificateParams::new(Vec::<String>::new()).map_err(text)?;
    ca.distinguished_name
        .push(DnType::CommonName, "Simulator Test CA");
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let ca_pem = ca.self_signed(&ca_key).map_err(text)?.pem();
    let issuer = Issuer::new(ca, ca_key);
    let server = issue(
        "simulator-rtu",
        &["localhost", "127.0.0.1"],
        ExtendedKeyUsagePurpose::ServerAuth,
        &issuer,
    )?;
    write(dir, "ca.pem", &ca_pem)?;
    write(dir, "server.pem", &server.0)?;
    write(dir, "server.key", &server.1)
}

pub fn accepts(file: &str, pem: &str) -> bool {
    let Some(header) = pem.lines().find(|line| line.starts_with("-----BEGIN ")) else {
        return false;
    };
    match file.ends_with(".key") {
        true => header.contains("PRIVATE KEY"),
        false => header.contains("CERTIFICATE"),
    }
}

fn issue(
    common_name: &str,
    subject_alt_names: &[&str],
    usage: ExtendedKeyUsagePurpose,
    issuer: &Issuer<'_, KeyPair>,
) -> Result<(String, String), String> {
    let key = rsa_key()?;
    let names = subject_alt_names
        .iter()
        .map(|name| name.to_string())
        .collect::<Vec<_>>();
    let mut params = CertificateParams::new(names).map_err(text)?;
    params
        .distinguished_name
        .push(DnType::CommonName, common_name);
    params.is_ca = IsCa::ExplicitNoCa;
    params.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyEncipherment,
    ];
    params.extended_key_usages = vec![usage];
    let certificate = params.signed_by(&key, issuer).map_err(text)?;
    Ok((certificate.pem(), key.serialize_pem()))
}

fn rsa_key() -> Result<KeyPair, String> {
    let key = RsaPrivateKey::new(&mut rand::thread_rng(), 2048).map_err(text)?;
    let pem = key.to_pkcs8_pem(LineEnding::LF).map_err(text)?;
    KeyPair::from_pem_and_sign_algo(&pem, &PKCS_RSA_SHA256).map_err(text)
}

fn write(dir: &Path, file: &str, content: &str) -> Result<(), String> {
    std::fs::write(dir.join(file), content).map_err(|e| format!("gagal menulis {file}: {e}"))
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_pem_matching_file_kind() {
        let certificate = "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----";
        let key = "-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----";
        assert!(accepts("ca.pem", certificate));
        assert!(accepts("server.key", key));
        assert!(!accepts("server.pem", key));
        assert!(!accepts("server.key", certificate));
        assert!(!accepts("ca.pem", "not a pem"));
    }
}

use std::path::{Path, PathBuf};

use dnp3::tcp::tls::{MinTlsVersion, TlsServerConfig};
use serde::Deserialize;

use crate::pki;

#[derive(Deserialize)]
pub struct Upload {
    ca: Option<String>,
    server_certificate: Option<String>,
    server_key: Option<String>,
}

impl Upload {
    fn files(self) -> Vec<(&'static str, String)> {
        [
            ("ca.pem", self.ca),
            ("server.pem", self.server_certificate),
            ("server.key", self.server_key),
        ]
        .into_iter()
        .filter_map(|(file, content)| content.filter(|c| !c.trim().is_empty()).map(|c| (file, c)))
        .collect()
    }
}

pub fn dir(data: &Path) -> PathBuf {
    data.parent().unwrap_or(Path::new(".")).join("tls")
}

pub async fn ensure(dir: PathBuf) -> Result<(), String> {
    blocking(move || pki::ensure(&dir)).await
}

pub async fn regenerate(dir: PathBuf) -> Result<(), String> {
    blocking(move || pki::generate(&dir)).await
}

pub async fn server_config(dir: PathBuf) -> Result<TlsServerConfig, String> {
    ensure(dir.clone()).await?;
    load(&dir)
}

pub async fn upload(dir: PathBuf, upload: Upload) -> Result<(), String> {
    let files = upload.files();
    if files.is_empty() {
        return Err("pilih minimal satu file sertifikat".into());
    }
    if let Some((file, _)) = files.iter().find(|(file, pem)| !pki::accepts(file, pem)) {
        return Err(format!("{file} bukan file PEM yang sesuai"));
    }
    ensure(dir.clone()).await?;
    let backup = files
        .iter()
        .map(|(file, _)| {
            (
                *file,
                std::fs::read_to_string(dir.join(file)).unwrap_or_default(),
            )
        })
        .collect::<Vec<_>>();
    write_all(&dir, &files)?;
    if let Err(err) = load(&dir) {
        write_all(&dir, &backup)?;
        return Err(format!("sertifikat ditolak, file lama dipulihkan: {err}"));
    }
    Ok(())
}

fn load(dir: &Path) -> Result<TlsServerConfig, String> {
    TlsServerConfig::full_pki(
        None,
        &dir.join("ca.pem"),
        &dir.join("server.pem"),
        &dir.join("server.key"),
        None,
        MinTlsVersion::V12,
    )
    .map_err(|e| format!("konfigurasi TLS gagal: {e}"))
}

fn write_all(dir: &Path, files: &[(&str, String)]) -> Result<(), String> {
    files.iter().try_for_each(|(file, content)| {
        std::fs::write(dir.join(file), content).map_err(|e| format!("gagal menulis {file}: {e}"))
    })
}

async fn blocking(
    task: impl FnOnce() -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|e| format!("gagal memproses sertifikat: {e}"))?
}

use crate::config::HttpProtocol;
use anyhow::{Context, Result};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{RootCertStore, ServerConfig};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::{Arc, Once};

static CRYPTO_PROVIDER: Once = Once::new();

fn ensure_crypto_provider() {
    CRYPTO_PROVIDER.call_once(|| {
        rustls::crypto::ring::default_provider()
            .install_default()
            .expect("failed to install rustls ring crypto provider");
    });
}

pub fn load_tls_config(
    cert_path: &Path,
    key_path: &Path,
    ca_path: Option<&Path>,
    http: HttpProtocol,
    key_password: Option<&str>,
) -> Result<Arc<ServerConfig>> {
    ensure_crypto_provider();
    let certs = load_certs(cert_path)?;
    let key = load_private_key(key_path, key_password)?;

    let mut config = build_server_config(certs, key, ca_path)?;

    config.alpn_protocols = match http {
        HttpProtocol::H1 => vec![b"http/1.1".to_vec()],
        HttpProtocol::H2 => vec![b"h2".to_vec()],
        HttpProtocol::Auto => vec![b"h2".to_vec(), b"http/1.1".to_vec()],
    };
    Ok(Arc::new(config))
}

/// TLS config for QUIC / HTTP/3 (ALPN `h3` only).
pub fn load_quic_tls_config(
    cert_path: &Path,
    key_path: &Path,
    ca_path: Option<&Path>,
    key_password: Option<&str>,
) -> Result<Arc<ServerConfig>> {
    ensure_crypto_provider();
    let certs = load_certs(cert_path)?;
    let key = load_private_key(key_path, key_password)?;

    let mut config = build_server_config(certs, key, ca_path)?;
    config.alpn_protocols = vec![b"h3".to_vec()];
    config.max_early_data_size = u32::MAX;
    Ok(Arc::new(config))
}

fn build_server_config(
    certs: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
    ca_path: Option<&Path>,
) -> Result<ServerConfig> {
    if let Some(ca) = ca_path {
        let mut roots = RootCertStore::empty();
        for cert in load_certs(ca)? {
            roots.add(cert).context("invalid CA certificate")?;
        }
        Ok(ServerConfig::builder()
            .with_client_cert_verifier(rustls::server::WebPkiClientVerifier::builder(Arc::new(
                roots,
            ))
            .build()
            .context("client cert verifier")?)
            .with_single_cert(certs, key)
            .context("TLS config with client auth")?)
    } else {
        Ok(ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .context("TLS config")?)
    }
}

fn load_certs(path: &Path) -> Result<Vec<CertificateDer<'static>>> {
    let file = File::open(path).with_context(|| format!("open cert {}", path.display()))?;
    let mut reader = BufReader::new(file);
    rustls_pemfile::certs(&mut reader)
        .collect::<Result<Vec<_>, _>>()
        .context("parse certificates")
}

fn load_private_key(path: &Path, password: Option<&str>) -> Result<PrivateKeyDer<'static>> {
    if let Some(pass) = password {
        let pem = std::fs::read(path).with_context(|| format!("read key {}", path.display()))?;
        let pkey = openssl::pkey::PKey::private_key_from_pem_passphrase(&pem, pass.as_bytes())
            .with_context(|| format!("decrypt key {}", path.display()))?;
        let der = pkey
            .private_key_to_der()
            .context("encode private key to DER")?;
        return Ok(PrivateKeyDer::Pkcs8(der.into()));
    }

    let file = File::open(path).with_context(|| format!("open key {}", path.display()))?;
    let mut reader = BufReader::new(file);
    for item in rustls_pemfile::read_all(&mut reader) {
        match item.context("read key")? {
            rustls_pemfile::Item::Pkcs1Key(key) => return Ok(key.into()),
            rustls_pemfile::Item::Pkcs8Key(key) => return Ok(key.into()),
            rustls_pemfile::Item::Sec1Key(key) => return Ok(key.into()),
            _ => continue,
        }
    }
    anyhow::bail!("no private key found in {}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_openssl_self_signed() {
        let dir = std::env::temp_dir().join("rusticorn_tls_test");
        let _ = std::fs::create_dir_all(&dir);
        let cert = dir.join("cert.pem");
        let key = dir.join("key.pem");
        std::process::Command::new("openssl")
            .args([
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-keyout",
                &key.to_string_lossy(),
                "-out",
                &cert.to_string_lossy(),
                "-days",
                "1",
                "-nodes",
                "-subj",
                "/CN=localhost",
                "-addext",
                "subjectAltName=DNS:localhost,IP:127.0.0.1",
            ])
            .status()
            .expect("openssl");
        let cfg = load_tls_config(&cert, &key, None, HttpProtocol::Auto, None).unwrap();
        assert!(!cfg.alpn_protocols.is_empty());
    }
}

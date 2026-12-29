//! TLS as libpq does it (`fe-secure-openssl.c`), on rustls: the `sslmode`
//! and the files of the certificates, the checks of the server's
//! certificate, and libpq's messages.
//!
//! What libpq reads from the environment and from the user's directory is
//! read here as well: `PGSSLMODE`, `PGSSLROOTCERT`, `PGSSLCRL`,
//! `PGSSLCERT` and `PGSSLKEY`, then `root.crt`, `root.crl`,
//! `postgresql.crt` and `postgresql.key` in `~/.postgresql`
//! (`%APPDATA%\postgresql` on Windows).
//!
//! Upstream: none

use std::io::{Read as _, Write as _};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use std::{future, io};

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{
    CryptoProvider, aws_lc_rs, verify_tls12_signature, verify_tls13_signature_with_raw_key,
};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{
    CertificateDer, CertificateRevocationListDer, PrivateKeyDer, ServerName,
    SubjectPublicKeyInfoDer, UnixTime,
};
use rustls::{
    AlertDescription, CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct,
    RootCertStore, SignatureScheme,
};
use sha2::{Digest as _, Sha256, Sha384, Sha512};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use x509_cert::Certificate;
use x509_cert::der::{Decode as _, Encode as _};
use x509_cert::ext::pkix::SubjectAltName;
use x509_cert::ext::pkix::name::GeneralName;

use super::libpq::{ConnInfo, PgError, strerror};
use super::socket::{Stream, timed_out};

/// `sslmode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SslMode {
    Disable,
    Allow,
    Prefer,
    Require,
    VerifyCa,
    VerifyFull,
}

impl SslMode {
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "disable" => Self::Disable,
            "allow" => Self::Allow,
            "prefer" => Self::Prefer,
            "require" => Self::Require,
            "verify-ca" => Self::VerifyCa,
            "verify-full" => Self::VerifyFull,
            _ => return None,
        })
    }

    /// Whether the first attempt asks for TLS.
    pub const fn starts_encrypted(self) -> bool {
        !matches!(self, Self::Disable | Self::Allow)
    }

    /// Whether a server without TLS is an error.
    pub const fn requires_tls(self) -> bool {
        matches!(self, Self::Require | Self::VerifyCa | Self::VerifyFull)
    }

    /// Whether an attempt that the server refused is made again the other
    /// way: without TLS for `prefer`, with TLS for `allow`.
    pub const fn retries(self, encrypted: bool) -> bool {
        matches!(
            (self, encrypted),
            (Self::Prefer, true) | (Self::Allow, false)
        )
    }
}

/// The TLS parameters of a connection, with their defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Settings {
    pub mode: SslMode,
    root_cert: Option<PathBuf>,
    crl: Option<PathBuf>,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
}

impl Settings {
    /// The parameters of `info`, then the environment, then the user's
    /// directory.
    pub fn resolve(
        info: &ConnInfo,
        environment: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, PgError> {
        let mode = info
            .sslmode
            .clone()
            .or_else(|| environment("PGSSLMODE"))
            .map_or(Ok(SslMode::Prefer), |mode| {
                SslMode::parse(&mode)
                    .ok_or_else(|| PgError::libpq(format!("invalid sslmode value: \"{mode}\"\n")))
            })?;
        let directory = if cfg!(windows) {
            environment("APPDATA").map(|data| Path::new(&data).join("postgresql"))
        } else {
            environment("HOME").map(|home| Path::new(&home).join(".postgresql"))
        };
        let file = |parameter: &Option<String>, variable: &str, name: &str| {
            parameter
                .clone()
                .or_else(|| environment(variable))
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
                .or_else(|| directory.as_ref().map(|directory| directory.join(name)))
        };
        Ok(Self {
            mode,
            root_cert: file(&info.sslrootcert, "PGSSLROOTCERT", "root.crt"),
            crl: file(&info.sslcrl, "PGSSLCRL", "root.crl"),
            cert: file(&info.sslcert, "PGSSLCERT", "postgresql.crt"),
            key: file(&info.sslkey, "PGSSLKEY", "postgresql.key"),
        })
    }

    /// `initialize_SSL()`: the certificates to trust and the client's own.
    fn client_config(&self) -> Result<ClientConfig, PgError> {
        let provider = Arc::new(aws_lc_rs::default_provider());
        let trust = match &self.root_cert {
            Some(path) if path.exists() => Some(Trust::load(path, self.crl.as_deref(), &provider)?),
            path if matches!(self.mode, SslMode::VerifyCa | SslMode::VerifyFull) => {
                let problem = path.as_ref().map_or_else(
                    || "could not get home directory to locate root certificate file".to_owned(),
                    |path| {
                        format!(
                            "root certificate file \"{}\" does not exist",
                            path.display()
                        )
                    },
                );
                return Err(PgError::libpq(format!(
                    "{problem}\nEither provide the file or change sslmode to disable server certificate verification.\n"
                )));
            }
            _ => None,
        };
        let builder = ClientConfig::builder_with_provider(Arc::clone(&provider))
            .with_safe_default_protocol_versions()
            .map_err(|e| tls_error(&e))?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Verifier { trust, provider }));
        match self.client_certificate()? {
            None => Ok(builder.with_no_client_auth()),
            Some((chain, path, key)) => builder
                .with_client_auth_cert(chain, key)
                .map_err(|error| key_error(&path, &key_problem(&error))),
        }
    }

    /// The client's certificate and its key, when there is a certificate.
    fn client_certificate(&self) -> Result<Option<ClientCertificate>, PgError> {
        let Some(path) = &self.cert else {
            return Ok(None);
        };
        let pem = match std::fs::read(path) {
            Ok(pem) => pem,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(None);
            }
            Err(e) => {
                return Err(PgError::libpq(format!(
                    "could not open certificate file \"{}\": {}\n",
                    path.display(),
                    strerror(&e)
                )));
            }
        };
        let chain = certificates(&pem);
        if chain.is_empty() {
            return Err(PgError::libpq(format!(
                "could not read certificate file \"{}\": no start line\n",
                path.display()
            )));
        }

        let path = self.key.clone().unwrap_or_default();
        let Ok(metadata) = std::fs::metadata(&path) else {
            return Err(PgError::libpq(format!(
                "certificate present, but not private key file \"{}\"\n",
                path.display()
            )));
        };
        if !metadata.is_file() {
            return Err(PgError::libpq(format!(
                "private key file \"{}\" is not a regular file\n",
                path.display()
            )));
        }
        if others_can_read(&metadata) {
            return Err(PgError::libpq(format!(
                "private key file \"{}\" has group or world access; file must have permissions u=rw (0600) or less if owned by the current user, or permissions u=rw,g=r (0640) or less if owned by root\n",
                path.display()
            )));
        }
        let pem = std::fs::read(&path).map_err(|e| key_error(&path, &strerror(&e)))?;
        match PrivateKeyDer::from_pem_slice(&pem) {
            Ok(key) => Ok(Some((chain, path, key))),
            // libpq asks for the password on the terminal, or in
            // `sslpassword`, which Doctrine does not pass on.
            Err(_) if is_encrypted(&pem) => Err(key_error(&path, "processing error")),
            Err(_) => Err(key_error(&path, "no start line")),
        }
    }
}

type ClientCertificate = (
    Vec<CertificateDer<'static>>,
    PathBuf,
    PrivateKeyDer<'static>,
);

fn key_error(path: &Path, problem: &str) -> PgError {
    PgError::libpq(format!(
        "could not load private key file \"{}\": {problem}\n",
        path.display()
    ))
}

fn key_problem(error: &rustls::Error) -> String {
    match error {
        rustls::Error::InconsistentKeys(_) => "key values mismatch".to_owned(),
        other => other.to_string(),
    }
}

/// Whether a private key in PEM is protected by a password.
fn is_encrypted(pem: &[u8]) -> bool {
    [
        &b"BEGIN ENCRYPTED PRIVATE KEY"[..],
        b"Proc-Type: 4,ENCRYPTED",
    ]
    .iter()
    .any(|mark| pem.windows(mark.len()).any(|window| window == *mark))
}

/// libpq's check of the permissions of the private key: the group may read
/// a key of root.
#[cfg(unix)]
fn others_can_read(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;

    let forbidden = if metadata.uid() == 0 { 0o037 } else { 0o077 };
    metadata.mode() & forbidden != 0
}

#[cfg(not(unix))]
fn others_can_read(_metadata: &std::fs::Metadata) -> bool {
    false
}

/// The certificates of a PEM file, up to the first that cannot be read.
fn certificates(pem: &[u8]) -> Vec<CertificateDer<'static>> {
    CertificateDer::pem_slice_iter(pem)
        .map_while(Result::ok)
        .collect()
}

/// What the server's certificate must lead to.
#[derive(Debug)]
struct Trust {
    /// `None` when no certificate of the file can be an authority.
    chains: Option<Arc<WebPkiServerVerifier>>,
    /// The certificates of the file. The server's own may be among them: a
    /// certificate signed by itself.
    certificates: Vec<CertificateDer<'static>>,
    checks_revocation: bool,
}

impl Trust {
    fn load(
        path: &Path,
        crl: Option<&Path>,
        provider: &Arc<CryptoProvider>,
    ) -> Result<Self, PgError> {
        let unreadable = |problem: &str| {
            PgError::libpq(format!(
                "could not read root certificate file \"{}\": {problem}\n",
                path.display()
            ))
        };
        let pem = std::fs::read(path).map_err(|e| unreadable(&strerror(&e)))?;
        let certificates = certificates(&pem);
        if certificates.is_empty() {
            return Err(unreadable("no certificate or crl found"));
        }
        // libpq ignores a revocation list that it cannot read.
        let lists: Vec<_> = crl
            .and_then(|crl| std::fs::read(crl).ok())
            .map_or_default(|pem| {
                CertificateRevocationListDer::pem_slice_iter(&pem)
                    .map_while(Result::ok)
                    .collect()
            });
        let checks_revocation = !lists.is_empty();
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(certificates.iter().cloned());
        let chains = (!roots.is_empty())
            .then(|| {
                WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::clone(provider))
                    .with_crls(lists)
                    .build()
            })
            .transpose()
            .map_err(|e| PgError::libpq(format!("SSL error: {e}\n")))?;
        Ok(Self {
            chains,
            certificates,
            checks_revocation,
        })
    }

    /// Whether a certificate signed by itself is one of the file, and not
    /// expired.
    fn has(&self, certificate: &CertificateDer<'_>, now: UnixTime) -> bool {
        !self.checks_revocation
            && self.certificates.iter().any(|known| known == certificate)
            && Certificate::from_der(certificate).is_ok_and(|certificate| {
                let certificate = certificate.tbs_certificate();
                let validity = certificate.validity();
                let now = Duration::from_secs(now.as_secs());
                certificate.issuer() == certificate.subject()
                    && (validity.not_before.to_unix_duration()
                        ..=validity.not_after.to_unix_duration())
                        .contains(&now)
            })
    }
}

/// The checks of the handshake: the chain of the server's certificate,
/// when there is a root certificate file. libpq compares the name after the
/// handshake ([`verify_name`]).
#[derive(Debug)]
struct Verifier {
    trust: Option<Trust>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let Some(trust) = &self.trust else {
            return Ok(ServerCertVerified::assertion());
        };
        if trust.has(end_entity, now) {
            return Ok(ServerCertVerified::assertion());
        }
        let Some(chains) = &trust.chains else {
            return Err(CertificateError::UnknownIssuer.into());
        };
        match chains.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
        {
            // The name is compared last, once the chain is good.
            Err(rustls::Error::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            )) => Ok(ServerCertVerified::assertion()),
            result => result,
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        // With the key alone: a certificate of X.509 version 1, which
        // OpenSSL makes without extensions, has a key like any other.
        let key = Certificate::from_der(cert)
            .and_then(|cert| cert.tbs_certificate().subject_public_key_info().to_der())
            .map_err(|_| CertificateError::BadEncoding)?;
        verify_tls13_signature_with_raw_key(
            message,
            &SubjectPublicKeyInfoDer::from(key),
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// OpenSSL's reason for an error of rustls, where libpq shows it.
fn reason(error: &rustls::Error) -> String {
    match error {
        rustls::Error::InvalidCertificate(_) => "certificate verify failed",
        rustls::Error::AlertReceived(alert) => match alert {
            AlertDescription::UnknownCA => "tlsv1 alert unknown ca",
            AlertDescription::BadCertificate => "sslv3 alert bad certificate",
            AlertDescription::UnsupportedCertificate => "sslv3 alert unsupported certificate",
            AlertDescription::CertificateRevoked => "sslv3 alert certificate revoked",
            AlertDescription::CertificateExpired => "sslv3 alert certificate expired",
            AlertDescription::CertificateUnknown => "sslv3 alert certificate unknown",
            AlertDescription::CertificateRequired => "tlsv13 alert certificate required",
            AlertDescription::HandshakeFailure => "sslv3 alert handshake failure",
            AlertDescription::ProtocolVersion => "tlsv1 alert protocol version",
            AlertDescription::DecryptError => "tlsv1 alert decrypt error",
            AlertDescription::InternalError => "tlsv1 alert internal error",
            _ => return error.to_string(),
        },
        _ => return error.to_string(),
    }
    .to_owned()
}

fn tls_error(error: &rustls::Error) -> PgError {
    PgError::libpq(format!("SSL error: {}\n", reason(error)))
}

/// The error of TLS inside an error of a read or a write.
pub(super) fn of_io(error: &io::Error) -> Option<PgError> {
    error
        .get_ref()?
        .downcast_ref::<rustls::Error>()
        .map(tls_error)
}

/// An encrypted stream: rustls on a stream of either mode. It reads no
/// more than rustls needs, as a blocking stream would wait for what the
/// server never sends.
struct Encryption {
    connection: ClientConnection,
    stream: Box<dyn Stream>,
}

impl Encryption {
    /// Runs `operation` of rustls until the stream is pending.
    fn poll<T>(
        &mut self,
        context: &mut Context<'_>,
        mut operation: impl FnMut(&mut ClientConnection, &mut Polled<'_, '_>) -> io::Result<T>,
    ) -> Poll<io::Result<T>> {
        loop {
            let mut polled = Polled {
                stream: Pin::new(&mut *self.stream),
                context,
                pending: false,
            };
            match operation(&mut self.connection, &mut polled) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    // rustls also stops after a write of its own. Only the
                    // stream wakes the caller.
                    if polled.pending {
                        return Poll::Pending;
                    }
                }
                outcome => return Poll::Ready(outcome),
            }
        }
    }
}

/// One poll of a stream as the reads and writes that rustls calls.
struct Polled<'a, 'b> {
    stream: Pin<&'a mut dyn Stream>,
    context: &'a mut Context<'b>,
    /// A read or a write was pending.
    pending: bool,
}

impl Polled<'_, '_> {
    fn outcome<T>(&mut self, outcome: Poll<io::Result<T>>) -> io::Result<T> {
        match outcome {
            Poll::Ready(outcome) => outcome,
            Poll::Pending => {
                self.pending = true;
                Err(io::ErrorKind::WouldBlock.into())
            }
        }
    }
}

impl io::Read for Polled<'_, '_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let mut buffer = ReadBuf::new(bytes);
        let read = self.stream.as_mut().poll_read(self.context, &mut buffer);
        self.outcome(read)?;
        Ok(buffer.filled().len())
    }
}

impl io::Write for Polled<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.stream.as_mut().poll_write(self.context, bytes);
        self.outcome(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        let flushed = self.stream.as_mut().poll_flush(self.context);
        self.outcome(flushed)
    }
}

impl AsyncRead for Encryption {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.poll(context, |connection, stream| {
            let read =
                rustls::Stream::new(connection, stream).read(buffer.initialize_unfilled())?;
            buffer.advance(read);
            Ok(())
        })
    }
}

impl AsyncWrite for Encryption {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.poll(context, |connection, stream| {
            rustls::Stream::new(connection, stream).write(bytes)
        })
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll(context, |connection, stream| {
            rustls::Stream::new(connection, stream).flush()
        })
    }

    /// The socket closes when it is dropped.
    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(context)
    }
}

impl Stream for Encryption {
    fn set_deadline(&mut self, deadline: Option<Instant>) -> io::Result<()> {
        self.stream.set_deadline(deadline)
    }

    fn set_polling(&mut self, wait: Option<Duration>) -> io::Result<()> {
        self.stream.set_polling(wait)
    }
}

/// Why there is no encrypted connection.
pub(super) enum HandshakeError {
    /// A read or a write waited past its timeout.
    TimedOut,
    Failed(PgError),
}

/// An encrypted connection and its data for SCRAM's channel binding
/// (`tls-server-end-point`), when the certificate gives any.
pub(super) type Encrypted = (Box<dyn Stream>, Option<Vec<u8>>);

/// `pqsecure_open_client()`: the TLS handshake on `stream`, whose server
/// agreed to TLS. `host` is the parameter `host`, not `hostaddr`.
pub(super) async fn open_client(
    stream: Box<dyn Stream>,
    settings: &Settings,
    host: Option<&str>,
) -> Result<Encrypted, HandshakeError> {
    let config = settings.client_config().map_err(HandshakeError::Failed)?;
    // The name goes to the server (SNI) when it is a name; an address does
    // not.
    let name = host
        .and_then(|host| ServerName::try_from(host.to_owned()).ok())
        .unwrap_or_else(|| ServerName::from(IpAddr::from([0, 0, 0, 0])));
    let connection = ClientConnection::new(Arc::new(config), name)
        .map_err(|e| HandshakeError::Failed(tls_error(&e)))?;
    let mut encryption = Encryption { connection, stream };
    while encryption.connection.is_handshaking() {
        future::poll_fn(|context| {
            encryption.poll(context, |connection, stream| connection.complete_io(stream))
        })
        .await
        .map_err(|e| {
            if timed_out(&e) {
                return HandshakeError::TimedOut;
            }
            HandshakeError::Failed(of_io(&e).unwrap_or_else(|| {
                let problem = if e.kind() == io::ErrorKind::UnexpectedEof {
                    "EOF detected".to_owned()
                } else {
                    strerror(&e)
                };
                PgError::libpq(format!("SSL SYSCALL error: {problem}\n"))
            }))
        })?;
    }

    let certificate = encryption
        .connection
        .peer_certificates()
        .and_then(<[CertificateDer<'_>]>::first)
        .cloned();
    let parsed = certificate
        .as_ref()
        .and_then(|certificate| Certificate::from_der(certificate).ok());
    if settings.mode == SslMode::VerifyFull {
        let names = parsed.as_ref().map_or_default(Names::of);
        verify_name(host, &names).map_err(|e| HandshakeError::Failed(PgError::libpq(e)))?;
    }
    let binding = certificate
        .zip(parsed)
        .and_then(|(der, parsed)| end_point(&der, &parsed));
    Ok((Box::new(encryption), binding))
}

/// `pgtls_get_peer_certificate_hash()`: the hash of the certificate, by
/// the algorithm of its signature (SHA-256 in the place of MD5 and SHA-1),
/// or `None` for a signature without one of its own.
fn end_point(der: &[u8], certificate: &Certificate) -> Option<Vec<u8>> {
    Some(
        match certificate.signature_algorithm().oid.to_string().as_str() {
            // RSA with MD5, SHA-1 or SHA-256, and ECDSA with SHA-1 or
            // SHA-256.
            "1.2.840.113549.1.1.4"
            | "1.2.840.113549.1.1.5"
            | "1.2.840.113549.1.1.11"
            | "1.2.840.10045.4.1"
            | "1.2.840.10045.4.3.2" => Sha256::digest(der).to_vec(),
            "1.2.840.113549.1.1.12" | "1.2.840.10045.4.3.3" => Sha384::digest(der).to_vec(),
            "1.2.840.113549.1.1.13" | "1.2.840.10045.4.3.4" => Sha512::digest(der).to_vec(),
            _ => return None,
        },
    )
}

/// A name of the server in its certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
enum AltName {
    Dns(String),
    Ip(IpAddr),
}

/// The names of a certificate.
#[derive(Debug, Clone, Default)]
struct Names {
    alternative: Vec<AltName>,
    common: Option<String>,
}

impl Names {
    fn of(certificate: &Certificate) -> Self {
        let certificate = certificate.tbs_certificate();
        let alternative = match certificate.get_extension::<SubjectAltName>() {
            Ok(Some((_, names))) => names
                .0
                .iter()
                .filter_map(|name| match name {
                    GeneralName::DnsName(name) => Some(AltName::Dns(name.as_str().to_owned())),
                    GeneralName::IpAddress(address) => {
                        let bytes = address.as_bytes();
                        <[u8; 4]>::try_from(bytes)
                            .map(IpAddr::from)
                            .or_else(|_| <[u8; 16]>::try_from(bytes).map(IpAddr::from))
                            .ok()
                            .map(AltName::Ip)
                    }
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        Self {
            alternative,
            common: certificate
                .subject()
                .common_name()
                .ok()
                .flatten()
                .map(|name| name.value().into_owned()),
        }
    }
}

/// `pq_verify_peer_name_matches_certificate()`: the alternative names, then
/// the common name when none of them is of the kind of `host`.
fn verify_name(host: Option<&str>, names: &Names) -> Result<(), String> {
    let Some(host) = host.filter(|host| !host.is_empty()) else {
        return Err("host name must be specified for a verified SSL connection\n".to_owned());
    };
    let address = host.parse::<IpAddr>().ok();
    let mut examined = Vec::new();
    let mut check_common = true;
    for name in &names.alternative {
        let matches = match name {
            AltName::Dns(name) => {
                check_common &= address.is_some();
                examined.push(name.clone());
                name_matches(name, host)?
            }
            AltName::Ip(ip) => {
                check_common &= address.is_none();
                examined.push(ip.to_string());
                address == Some(*ip)
            }
        };
        if matches {
            return Ok(());
        }
    }
    if check_common && let Some(name) = &names.common {
        examined.push(name.clone());
        if name_matches(name, host)? {
            return Ok(());
        }
    }
    Err(match examined.as_slice() {
        [] => "could not get server's host name from server certificate\n".to_owned(),
        [name] => {
            format!("server certificate for \"{name}\" does not match host name \"{host}\"\n")
        }
        [name, others @ ..] => format!(
            "server certificate for \"{name}\" (and {} other name{}) does not match host name \"{host}\"\n",
            others.len(),
            if others.len() == 1 { "" } else { "s" }
        ),
    })
}

/// A name of a certificate is `host`, or `*.` and all of `host` after its
/// first label.
fn name_matches(name: &str, host: &str) -> Result<bool, String> {
    if name.contains('\0') {
        return Err("SSL certificate's name contains embedded null\n".to_owned());
    }
    Ok(name.eq_ignore_ascii_case(host)
        || name.strip_prefix("*.").is_some_and(|domain| {
            host.split_once('.')
                .is_some_and(|(label, rest)| !label.is_empty() && rest.eq_ignore_ascii_case(domain))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(alternative: &[AltName], common: Option<&str>) -> Names {
        Names {
            alternative: alternative.to_vec(),
            common: common.map(str::to_owned),
        }
    }

    fn dns(name: &str) -> AltName {
        AltName::Dns(name.to_owned())
    }

    #[test]
    fn a_wildcard_stands_for_one_label() {
        for (name, host, matches) in [
            ("db.test", "DB.test", true),
            ("*.db.test", "a.db.test", true),
            ("*.db.test", "a.b.db.test", false),
            ("*.db.test", "db.test", false),
            ("*.db.test", ".db.test", false),
            ("a*.db.test", "ab.db.test", false),
            ("*", "localhost", false),
        ] {
            assert_eq!(name_matches(name, host), Ok(matches), "{name} {host}");
        }
        assert!(name_matches("db.test\0.example", "db.test").is_err());
    }

    #[test]
    fn the_common_name_counts_without_a_name_of_the_kind_of_the_host() {
        let ip = AltName::Ip(IpAddr::from([127, 0, 0, 1]));
        let common = Some("localhost");
        assert_eq!(verify_name(common, &names(&[], common)), Ok(()));
        assert_eq!(
            verify_name(common, &names(std::slice::from_ref(&ip), common)),
            Ok(())
        );
        assert_eq!(verify_name(Some("127.0.0.1"), &names(&[ip], None)), Ok(()));
        assert_eq!(
            verify_name(common, &names(&[dns("db.example")], common)),
            Err(
                "server certificate for \"db.example\" does not match host name \"localhost\"\n"
                    .to_owned()
            )
        );
        assert_eq!(
            verify_name(Some("::1"), &names(&[dns("a"), dns("b")], common)),
            Err("server certificate for \"a\" (and 2 other names) does not match host name \"::1\"\n".to_owned())
        );
        assert_eq!(
            verify_name(common, &Names::default()),
            Err("could not get server's host name from server certificate\n".to_owned())
        );
        assert_eq!(
            verify_name(None, &names(&[], common)),
            Err("host name must be specified for a verified SSL connection\n".to_owned())
        );
    }

    #[test]
    fn the_parameters_come_before_the_environment_and_the_home_directory() {
        let environment = |name: &str| {
            match name {
                "PGSSLMODE" => Some("verify-full"),
                "PGSSLROOTCERT" => Some("environment.crt"),
                "PGSSLCERT" => Some(""),
                "HOME" | "APPDATA" => Some("home"),
                _ => None,
            }
            .map(str::to_owned)
        };
        let home = Path::new("home").join(if cfg!(windows) {
            "postgresql"
        } else {
            ".postgresql"
        });
        let mut info = ConnInfo::default();
        let settings = Settings::resolve(&info, environment).unwrap();
        assert_eq!(settings.mode, SslMode::VerifyFull);
        assert_eq!(settings.root_cert, Some("environment.crt".into()));
        assert_eq!(settings.cert, Some(home.join("postgresql.crt")));
        assert_eq!(settings.crl, Some(home.join("root.crl")));

        info.sslmode = Some("allow".to_owned());
        info.sslrootcert = Some("parameter.crt".to_owned());
        let settings = Settings::resolve(&info, environment).unwrap();
        assert_eq!(settings.mode, SslMode::Allow);
        assert_eq!(settings.root_cert, Some("parameter.crt".into()));

        let settings = Settings::resolve(&ConnInfo::default(), |_| None).unwrap();
        assert_eq!(settings.mode, SslMode::Prefer);
        assert_eq!(settings.root_cert, None);
    }
}

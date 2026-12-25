//! TLS as mysqlnd does it, for the `pdo_mysql` and `mysqli` drivers, on the
//! `mysql` crate's rustls: which options ask for TLS, when the server's
//! certificate is checked, and mysqlnd's errors.
//!
//! mysqlnd asks for TLS when the caller names a file or a cipher (or, with
//! mysqli, `MYSQLI_CLIENT_SSL`), and never falls back to a connection
//! without it.
//!
//! Upstream: none

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use mysql::{ClientIdentity, SslOpts};
use rustls::crypto::aws_lc_rs;
use rustls::{CipherSuite, SupportedCipherSuite};
use tempfile::NamedTempFile;

/// The arguments of `mysqli::ssl_set()` and the `PDO::MYSQL_ATTR_SSL_*`
/// attributes; `None` for one that was not given.
#[derive(Debug, Clone, Default)]
pub(crate) struct Files {
    pub key: Option<String>,
    pub cert: Option<String>,
    pub ca: Option<String>,
    pub capath: Option<String>,
    pub cipher: Option<String>,
}

impl Files {
    /// Whether any is given, which asks for TLS.
    pub const fn any(&self) -> bool {
        self.key.is_some()
            || self.cert.is_some()
            || self.ca.is_some()
            || self.capath.is_some()
            || self.cipher.is_some()
    }
}

/// The options of the `mysql` crate for a connection with TLS.
#[derive(Debug)]
pub(crate) struct Tls {
    pub options: SslOpts,
    /// The same for the `mysql_async` crate, or `None` for a list of
    /// ciphers, which that crate cannot take.
    pub async_options: Option<mysql_async::SslOpts>,
    /// The certificates of `ssl_capath`, as one file: read while the
    /// connection is made.
    _authorities: Option<NamedTempFile>,
}

/// mysqlnd's error for a handshake that failed, and for the files it could
/// not use: a code and a message.
pub(crate) type Problem = (i64, &'static str);

/// Also what TLS through a Unix socket gives: PHP has none there, and the
/// `mysql` crate would go on without it.
pub(crate) const CANNOT_CONNECT: Problem = (2002, "Cannot connect to MySQL using SSL");
const GONE_AWAY: Problem = (2006, "MySQL server has gone away");

impl Tls {
    /// `verify`: whether the certificate of the server must be good, and
    /// name the host.
    pub fn new(files: &Files, verify: bool) -> Result<Self, Problem> {
        // The `mysql` crate uses the process's provider. It stops the
        // program when there is none and rustls has two to choose from. A
        // provider that the program installed stays.
        let _ = aws_lc_rs::default_provider().install_default();

        let mut options = SslOpts::default().with_danger_accept_invalid_certs(!verify);
        let mut async_options =
            mysql_async::SslOpts::default().with_danger_accept_invalid_certs(!verify);
        let mut authorities = None;
        if verify {
            let path = match &files.capath {
                None => files.ca.as_ref().map(PathBuf::from),
                Some(directory) => {
                    let file = bundle(Path::new(directory), files.ca.as_deref())
                        .map_err(|_| CANNOT_CONNECT)?;
                    Some(authorities.insert(file).path().to_owned())
                }
            };
            async_options =
                async_options.with_root_certs(path.clone().map(Into::into).into_iter().collect());
            options = options.with_root_cert_path(path);
        }
        if let Some(cert) = &files.cert {
            // The key may be in the file of the certificate.
            let key = files.key.as_ref().unwrap_or(cert);
            async_options =
                async_options.with_client_identity(Some(mysql_async::ClientIdentity::new(
                    PathBuf::from(cert).into(),
                    PathBuf::from(key).into(),
                )));
            options = options.with_client_identity(Some(ClientIdentity::new(
                PathBuf::from(cert),
                PathBuf::from(key),
            )));
        }
        if let Some(ciphers) = &files.cipher {
            let suites = cipher_suites(ciphers).ok_or(CANNOT_CONNECT)?;
            options = options.with_cipher_suites(&suites);
        }
        Ok(Self {
            options,
            async_options: files.cipher.is_none().then_some(async_options),
            _authorities: authorities,
        })
    }
}

/// The certificates that OpenSSL finds in `ssl_capath` (`c_rehash` names
/// them by the hash of their subject, `1a2b3c4d.0`), after those of
/// `ssl_ca`, in one file.
fn bundle(directory: &Path, ca: Option<&str>) -> io::Result<NamedTempFile> {
    let mut file = NamedTempFile::new()?;
    let mut empty = true;
    let mut add = |path: &Path| -> io::Result<()> {
        // OpenSSL goes on without a file that it cannot read.
        if let Ok(pem) = std::fs::read(path)
            && pem
                .windows(PEM_CERTIFICATE.len())
                .any(|window| window == PEM_CERTIFICATE)
        {
            empty = false;
            file.write_all(&pem)?;
            file.write_all(b"\n")?;
        }
        Ok(())
    };
    if let Some(ca) = ca {
        add(Path::new(ca))?;
    }
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        if entry.file_name().to_str().is_some_and(is_hash_name) {
            add(&entry.path())?;
        }
    }
    if empty {
        return Err(io::ErrorKind::NotFound.into());
    }
    file.flush()?;
    Ok(file)
}

const PEM_CERTIFICATE: &[u8] = b"-----BEGIN CERTIFICATE-----";

fn is_hash_name(name: &str) -> bool {
    name.split_once('.').is_some_and(|(hash, number)| {
        hash.len() == 8
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit())
    })
}

/// OpenSSL's name of a cipher suite of TLS 1.2 that rustls has.
const fn openssl_name(suite: CipherSuite) -> Option<&'static str> {
    Some(match suite {
        CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384 => "ECDHE-ECDSA-AES256-GCM-SHA384",
        CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256 => "ECDHE-ECDSA-AES128-GCM-SHA256",
        CipherSuite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256 => {
            "ECDHE-ECDSA-CHACHA20-POLY1305"
        }
        CipherSuite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384 => "ECDHE-RSA-AES256-GCM-SHA384",
        CipherSuite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256 => "ECDHE-RSA-AES128-GCM-SHA256",
        CipherSuite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256 => "ECDHE-RSA-CHACHA20-POLY1305",
        _ => return None,
    })
}

/// The suites of an OpenSSL cipher list (`SSL_CTX_set_cipher_list()`), or
/// `None` when it names no cipher that OpenSSL knows. The list is about
/// TLS 1.2: the suites of TLS 1.3 stay. A group of ciphers (`HIGH`) stands
/// for all the suites that rustls has, which are all strong ones.
fn cipher_suites(list: &str) -> Option<Vec<SupportedCipherSuite>> {
    let words: Vec<&str> = list
        .split([':', ',', ' ', ';'])
        .filter(|word| !word.is_empty())
        .collect();
    let excluded: Vec<&str> = words
        .iter()
        .filter_map(|word| word.strip_prefix(['!', '-']))
        .collect();
    let named: Vec<&str> = words
        .iter()
        .filter(|word| !word.starts_with(['!', '-', '+', '@']))
        .copied()
        .collect();
    let group = named.iter().any(|word| word.split('+').all(is_group));
    if !group && !named.iter().any(|word| is_cipher(word)) {
        return None;
    }
    Some(
        aws_lc_rs::ALL_CIPHER_SUITES
            .iter()
            .filter(|suite| {
                openssl_name(suite.suite()).is_none_or(|name| {
                    (group || named.contains(&name)) && !excluded.contains(&name)
                })
            })
            .copied()
            .collect(),
    )
}

fn is_group(word: &str) -> bool {
    matches!(
        word,
        "ALL"
            | "DEFAULT"
            | "HIGH"
            | "FIPS"
            | "TLSv1.2"
            | "ECDHE"
            | "EECDH"
            | "kECDHE"
            | "kEECDH"
            | "ECDH"
            | "ECDSA"
            | "aECDSA"
            | "aRSA"
            | "RSA"
            | "AES"
            | "AES128"
            | "AES256"
            | "AESGCM"
            | "CHACHA20"
            | "SHA256"
            | "SHA384"
    )
}

/// Whether a name is made of the parts of OpenSSL's names of ciphers.
fn is_cipher(name: &str) -> bool {
    name.contains('-')
        && name.split('-').all(|part| {
            matches!(
                part,
                "ECDHE"
                    | "DHE"
                    | "ADH"
                    | "AECDH"
                    | "RSA"
                    | "ECDSA"
                    | "DSS"
                    | "PSK"
                    | "SRP"
                    | "AES"
                    | "AES128"
                    | "AES256"
                    | "128"
                    | "256"
                    | "ARIA128"
                    | "ARIA256"
                    | "CAMELLIA128"
                    | "CAMELLIA256"
                    | "CHACHA20"
                    | "POLY1305"
                    | "GCM"
                    | "CBC"
                    | "CCM"
                    | "CCM8"
                    | "NULL"
                    | "MD5"
                    | "SHA"
                    | "SHA256"
                    | "SHA384"
            )
        })
}

/// mysqlnd's error for what failed while a connection with TLS was made,
/// or `None` for an error that has nothing to do with TLS.
pub(crate) fn connect_problem(error: &mysql::Error) -> Option<Problem> {
    // mysqlnd asks for TLS whatever the server says; one without TLS closes
    // the connection.
    if matches!(
        error,
        mysql::Error::DriverError(mysql::DriverError::TlsNotSupported)
    ) {
        return Some(GONE_AWAY);
    }
    // The crate's error does not give its cause as `source()`.
    let cause: Option<&(dyn std::error::Error + 'static)> = match error {
        mysql::Error::IoError(error) => Some(error),
        mysql::Error::CodecError(error) => Some(error),
        mysql::Error::TlsError(error) => Some(error),
        _ => None,
    };
    if let Some(error) = rustls_error(cause) {
        return Some(handshake_problem(error));
    }
    match error {
        mysql::Error::TlsError(_) => Some(CANNOT_CONNECT),
        mysql::Error::IoError(e) if is_file_error(e) => Some(CANNOT_CONNECT),
        _ => None,
    }
}

/// [`connect_problem`] for an error of the `mysql_async` crate.
pub(crate) fn async_connect_problem(error: &mysql_async::Error) -> Option<Problem> {
    use mysql_async::{DriverError, Error, IoError};

    let error = match error {
        Error::Driver(DriverError::NoClientSslFlagFromServer) => return Some(GONE_AWAY),
        Error::Driver(DriverError::NoKeyFound) => return Some(CANNOT_CONNECT),
        Error::Io(error) => error,
        _ => return None,
    };
    let cause: &(dyn std::error::Error + 'static) = match error {
        IoError::Io(error) => error,
        IoError::Tls(mysql_async::TlsError::Tls(error)) => error,
        IoError::Tls(_) => return Some(CANNOT_CONNECT),
    };
    if let Some(error) = rustls_error(Some(cause)) {
        return Some(handshake_problem(error));
    }
    match error {
        IoError::Io(error) if is_file_error(error) => Some(CANNOT_CONNECT),
        _ => None,
    }
}

/// mysqlnd's error for rustls's. The server's refusal of the client's
/// certificate comes after the handshake (TLS 1.3), as the end of the
/// connection.
const fn handshake_problem(error: &rustls::Error) -> Problem {
    match error {
        rustls::Error::AlertReceived(_) => GONE_AWAY,
        _ => CANNOT_CONNECT,
    }
}

/// Whether a file of the options gave this error.
fn is_file_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound
            | io::ErrorKind::PermissionDenied
            | io::ErrorKind::IsADirectory
            | io::ErrorKind::InvalidData
            | io::ErrorKind::InvalidInput
    )
}

/// The error of rustls that is `cause` or one of its causes.
fn rustls_error<'a>(
    mut cause: Option<&'a (dyn std::error::Error + 'static)>,
) -> Option<&'a rustls::Error> {
    while let Some(error) = cause {
        if let Some(error) = error.downcast_ref::<rustls::Error>() {
            return Some(error);
        }
        cause = match error
            .downcast_ref::<io::Error>()
            .and_then(io::Error::get_ref)
        {
            Some(inner) => Some(inner),
            None => error.source(),
        };
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &str) -> Option<Vec<&'static str>> {
        cipher_suites(list).map(|suites| {
            suites
                .iter()
                .filter_map(|suite| openssl_name(suite.suite()))
                .collect()
        })
    }

    #[test]
    fn a_cipher_list_chooses_the_suites_of_tls_1_2() {
        assert_eq!(
            names("ECDHE-RSA-AES128-GCM-SHA256,AES128-SHA"),
            Some(vec!["ECDHE-RSA-AES128-GCM-SHA256"])
        );
        assert_eq!(names("AES128-SHA"), Some(vec![]));
        assert_eq!(names("nonsense:HIGH").map(|names| names.len()), Some(6));
        assert_eq!(
            names("ECDHE+AESGCM:!ECDHE-RSA-AES128-GCM-SHA256").map(|names| names.len()),
            Some(5)
        );
        for unknown in ["", "nonsense", "!ALL", "TLS_AES_128_GCM_SHA256"] {
            assert_eq!(names(unknown), None, "{unknown}");
        }
        // TLS 1.3 stays.
        assert_eq!(
            cipher_suites("AES128-SHA").map(|suites| suites.len()),
            Some(3)
        );
    }

    #[test]
    fn a_directory_of_authorities_has_hash_names() {
        assert!(is_hash_name("1a2b3c4d.0"));
        for other in [
            "ca.crt",
            "1a2b3c4d",
            "1a2b3c4d.",
            "1a2b3c4d.r0",
            "1a2b3c4.0",
        ] {
            assert!(!is_hash_name(other), "{other}");
        }
    }
}

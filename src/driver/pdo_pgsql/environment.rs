//! What libpq adds to the parameters of a connection, in this order:
//!
//! 1. The section `PGSERVICE` of a service file: `PGSERVICEFILE`, or
//!    `~/.pg_service.conf` and then `pg_service.conf` in `PGSYSCONFDIR`.
//! 2. The `PG*` variables.
//! 3. For a connection without a password, the password file:
//!    `PGPASSFILE` or `~/.pgpass`.
//!
//! On Windows the two files of the user are `.pg_service.conf` and
//! `pgpass.conf` in `%APPDATA%\postgresql`.
//!
//! Not read: `PGTARGETSESSIONATTRS`, `PGREQUIREPEER`, the limits of the TLS
//! version, and the variables of Kerberos and GSSAPI.
//!
//! Upstream: none

use std::path::Path;

use super::libpq::{ConnInfo, PgError};

/// `getenv()`.
pub(super) type Variables<'a> = &'a (dyn Fn(&str) -> Option<String> + Sync);

type Field = fn(&mut ConnInfo) -> &mut Option<String>;

/// The options that the port has: their keyword, their variable and their
/// place.
const OPTIONS: [(&str, Option<&str>, Field); 18] = [
    ("host", Some("PGHOST"), |info| &mut info.host),
    ("hostaddr", Some("PGHOSTADDR"), |info| &mut info.hostaddr),
    ("port", Some("PGPORT"), |info| &mut info.port),
    ("dbname", Some("PGDATABASE"), |info| &mut info.dbname),
    ("user", Some("PGUSER"), |info| &mut info.user),
    ("password", Some("PGPASSWORD"), |info| &mut info.password),
    ("passfile", Some("PGPASSFILE"), |info| &mut info.passfile),
    ("connect_timeout", Some("PGCONNECT_TIMEOUT"), |info| {
        &mut info.connect_timeout
    }),
    ("channel_binding", Some("PGCHANNELBINDING"), |info| {
        &mut info.channel_binding
    }),
    ("options", Some("PGOPTIONS"), |info| &mut info.options),
    ("application_name", Some("PGAPPNAME"), |info| {
        &mut info.application_name
    }),
    ("client_encoding", Some("PGCLIENTENCODING"), |info| {
        &mut info.client_encoding
    }),
    // `super::tls` reads their variables.
    ("sslmode", None, |info| &mut info.sslmode),
    ("sslrootcert", None, |info| &mut info.sslrootcert),
    ("sslcert", None, |info| &mut info.sslcert),
    ("sslkey", None, |info| &mut info.sslkey),
    ("sslcrl", None, |info| &mut info.sslcrl),
    ("fallback_application_name", None, |info| {
        &mut info.fallback_application_name
    }),
];

/// The other options of libpq: a service file may have them, and the port
/// does not use them.
const UNUSED: [&str; 18] = [
    "sslcompression",
    "authtype",
    "tty",
    "keepalives",
    "keepalives_idle",
    "keepalives_interval",
    "keepalives_count",
    "tcp_user_timeout",
    "sslcrldir",
    "sslpassword",
    "sslsni",
    "requirepeer",
    "ssl_min_protocol_version",
    "ssl_max_protocol_version",
    "gssencmode",
    "krbsrvname",
    "replication",
    "target_session_attrs",
];

/// The session parameters that libpq sets from a variable.
const SESSION: [(&str, &str); 3] = [
    ("PGDATESTYLE", "datestyle"),
    ("PGTZ", "timezone"),
    ("PGGEQO", "geqo"),
];

/// `conninfo_add_defaults()`: `info` with what the service file and the
/// variables have for the options that it does not set.
pub(super) fn complete(info: &ConnInfo, variables: Variables<'_>) -> Result<ConnInfo, PgError> {
    let mut info = info.clone();
    add_service(&mut info, variables)?;
    for (_, variable, field) in OPTIONS {
        let option = field(&mut info);
        if option.is_none() {
            *option = variable.and_then(variables);
        }
    }
    if info.passfile.as_ref().is_none_or(String::is_empty) {
        let name = if cfg!(windows) {
            "pgpass.conf"
        } else {
            ".pgpass"
        };
        info.passfile = home(variables).map(|home| format!("{home}/{name}"));
    }
    if info.client_encoding.as_deref() == Some("auto") {
        // The encoding of the locale, which is `C` in PHP.
        info.client_encoding = Some("SQL_ASCII".to_owned());
    }
    Ok(info)
}

/// `pqGetHomeDirectory()`.
fn home(variables: Variables<'_>) -> Option<String> {
    if cfg!(windows) {
        variables("APPDATA").map(|data| format!("{data}/postgresql"))
    } else {
        variables("HOME").filter(|home| !home.is_empty())
    }
}

/// `parseServiceInfo()`.
fn add_service(info: &mut ConnInfo, variables: Variables<'_>) -> Result<(), PgError> {
    let Some(service) = variables("PGSERVICE") else {
        return Ok(());
    };
    let user_file = variables("PGSERVICEFILE").or_else(|| {
        home(variables)
            .map(|home| format!("{home}/.pg_service.conf"))
            .filter(|file| Path::new(file).exists())
    });
    if let Some(file) = user_file
        && add_section(info, &service, &file)?
    {
        return Ok(());
    }
    // Debian's directory, as in the PHP image.
    let directory =
        variables("PGSYSCONFDIR").unwrap_or_else(|| "/etc/postgresql-common".to_owned());
    let file = format!("{directory}/pg_service.conf");
    if Path::new(&file).exists() && add_section(info, &service, &file)? {
        return Ok(());
    }
    Err(PgError::libpq(format!(
        "definition of service \"{service}\" not found\n"
    )))
}

/// `parseServiceFile()`: whether the file has the section.
fn add_section(info: &mut ConnInfo, service: &str, file: &str) -> Result<bool, PgError> {
    let Ok(text) = std::fs::read(file) else {
        return Err(PgError::libpq(format!(
            "service file \"{file}\" not found\n"
        )));
    };
    let text = String::from_utf8_lossy(&text);
    let is_space = |c: char| c.is_ascii_whitespace() || c == '\x0b';
    let mut found = false;
    for (line, number) in text
        .lines()
        .map(|line| line.trim_matches(is_space))
        .zip(1..)
    {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[') {
            if found {
                break;
            }
            found = name
                .strip_prefix(service)
                .is_some_and(|rest| rest.starts_with(']'));
            continue;
        }
        if !found {
            continue;
        }
        let syntax_error = || {
            PgError::libpq(format!(
                "syntax error in service file \"{file}\", line {number}\n"
            ))
        };
        let (keyword, value) = line.split_once('=').ok_or_else(syntax_error)?;
        if keyword == "service" {
            return Err(PgError::libpq(format!(
                "nested service specifications not supported in service file \"{file}\", line {number}\n"
            )));
        }
        if let Some((.., field)) = OPTIONS.iter().find(|(name, ..)| *name == keyword) {
            field(info).get_or_insert_with(|| value.to_owned());
        } else if !UNUSED.contains(&keyword) {
            return Err(syntax_error());
        }
    }
    Ok(found)
}

/// The session parameters of the startup message that come from the
/// variables (`EnvironmentOptions`).
pub(super) fn session_parameters(variables: Variables<'_>) -> Vec<(&'static str, String)> {
    SESSION
        .into_iter()
        .filter_map(|(variable, name)| Some((name, variables(variable)?)))
        .filter(|(_, value)| !value.eq_ignore_ascii_case("default"))
        .collect()
}

/// `parse_int_param()`: the integer of an option, with spaces around it.
pub(super) fn integer(value: &str, option: &str) -> Result<i32, PgError> {
    value.trim_ascii().parse().map_err(|_| {
        PgError::libpq(format!(
            "invalid integer value \"{value}\" for connection option \"{option}\"\n"
        ))
    })
}

/// `pg_fe_getauthname()`: the user of the operating system.
pub(super) fn operating_system_user() -> String {
    entry_of_this_user().unwrap_or_else(|| {
        let variable = if cfg!(windows) { "USERNAME" } else { "USER" };
        std::env::var(variable).unwrap_or_default()
    })
}

/// The name in `/etc/passwd` of the user who runs this process.
#[cfg(unix)]
fn entry_of_this_user() -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;

    let id = std::fs::metadata("/proc/self").ok()?.uid().to_string();
    let users = std::fs::read_to_string("/etc/passwd").ok()?;
    users.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        (fields.nth(1)? == id).then(|| name.to_owned())
    })
}

#[cfg(not(unix))]
const fn entry_of_this_user() -> Option<String> {
    None
}

/// What a line of the password file must name.
pub(super) struct Server<'a> {
    pub host: &'a str,
    pub port: &'a str,
    pub dbname: &'a str,
    pub user: &'a str,
}

/// `passwordFromFile()`: the password of the first line of `file` for the
/// server.
pub(super) fn password_from_file(file: &str, server: &Server<'_>) -> Option<String> {
    let metadata = std::fs::metadata(file).ok()?;
    if !metadata.is_file() {
        warn(&format!("password file \"{file}\" is not a plain file"));
        return None;
    }
    if others_can_read(&metadata) {
        warn(&format!(
            "password file \"{file}\" has group or world access; permissions should be u=rw (0600) or less"
        ));
        return None;
    }
    let text = std::fs::read(file).ok()?;
    let text = String::from_utf8_lossy(&text);
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .find_map(|line| {
            let password = [server.host, server.port, server.dbname, server.user]
                .into_iter()
                .try_fold(line, field_of)?;
            Some(without_escapes(password))
        })
}

/// `pwdfMatchesString()`: what follows the first field of `line` and its
/// colon, when the field is `*` or `token` (with `\` before a `:` or a
/// `\`).
fn field_of<'a>(line: &'a str, token: &str) -> Option<&'a str> {
    if let Some(rest) = line.strip_prefix("*:") {
        return Some(rest);
    }
    let mut rest = line.chars();
    for expected in token.chars() {
        let mut c = rest.next().filter(|&c| c != ':')?;
        if c == '\\' {
            c = rest.next()?;
        }
        if c != expected {
            return None;
        }
    }
    rest.as_str().strip_prefix(':')
}

/// The password up to the next field, without its escapes.
fn without_escapes(text: &str) -> String {
    let mut password = String::new();
    let mut characters = text.chars();
    while let Some(c) = characters.next().filter(|&c| c != ':') {
        password.push(if c == '\\' {
            characters.next().unwrap_or(c)
        } else {
            c
        });
    }
    password
}

#[cfg(unix)]
fn others_can_read(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;

    metadata.mode() & 0o077 != 0
}

#[cfg(not(unix))]
const fn others_can_read(_metadata: &std::fs::Metadata) -> bool {
    false
}

/// libpq writes these warnings to the standard error of PHP.
fn warn(message: &str) {
    eprintln!("WARNING: {message}");
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering};

    use php2rs_compatibility_tools::value::{Key, PhpArray, Value};
    use serde_json::Value as Json;

    use super::*;
    use crate::driver::mode::{Mode, complete};
    use crate::driver::pdo_pgsql;
    use crate::driver::pdo_pgsql::libpq::PgConn;

    const VECTORS: &str = include_str!("../../../tests/data/pgsql_environment.json");

    fn read<const N: usize>(socket: &mut TcpStream) -> Option<[u8; N]> {
        let mut bytes = [0; N];
        socket.read_exact(&mut bytes).ok().map(|()| bytes)
    }

    fn read_body(socket: &mut TcpStream) -> Option<Vec<u8>> {
        let length = u32::from_be_bytes(read(socket)?);
        let mut body = vec![0; usize::try_from(length).unwrap() - 4];
        socket.read_exact(&mut body).ok().map(|()| body)
    }

    /// The parameters of the startup message and the password.
    type Seen = (Vec<(String, String)>, Option<String>);

    /// The mock server of the recorder: the parameters of the startup
    /// message and the password.
    fn serve(mut socket: TcpStream) -> Option<Seen> {
        loop {
            let body = read_body(&mut socket)?;
            // SSLRequest.
            if body == 80_877_103_u32.to_be_bytes() {
                socket.write_all(b"N").unwrap();
                continue;
            }
            let text = String::from_utf8(body[4..body.len() - 2].to_vec()).unwrap();
            let words: Vec<&str> = text.split('\0').collect();
            let parameters = words
                .chunks(2)
                .map(|pair| (pair[0].to_owned(), pair[1].to_owned()))
                .collect();
            socket.write_all(b"R\0\0\0\x08\0\0\0\x03").unwrap();
            let password = read::<1>(&mut socket)
                .and_then(|_| read_body(&mut socket))
                .map(|body| String::from_utf8(body[..body.len() - 1].to_vec()).unwrap());
            if password.is_some() {
                let fields = b"SFATAL\0VFATAL\0C28P01\0Mno\0\0";
                let length = u32::try_from(fields.len() + 4).unwrap();
                socket.write_all(b"E").unwrap();
                socket.write_all(&length.to_be_bytes()).unwrap();
                socket.write_all(fields).unwrap();
            }
            return Some((parameters, password));
        }
    }

    /// Writes the recorded files of the user.
    fn write_files(case: &Json, directory: &str, fill: impl Fn(&str) -> String) {
        for (file, content) in case["files"].as_object().into_iter().flatten() {
            let path = Path::new(directory).join(file_name(file));
            std::fs::write(&path, fill(content["text"].as_str().unwrap())).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;

                let mode = u32::from_str_radix(content["mode"].as_str().unwrap(), 8).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            }
        }
    }

    /// The name of a recorded file on this system.
    fn file_name(name: &str) -> &str {
        match name {
            ".pgpass" if cfg!(windows) => "pgpass.conf",
            name => name,
        }
    }

    fn replay(case: &Json) {
        let name = format!("{} ({})", case["name"], case["driver"]);
        let home = tempfile::tempdir().unwrap();
        // The directory for the files of the user.
        let directory = if cfg!(windows) {
            format!("{}/postgresql", home.path().display())
        } else {
            home.path().display().to_string()
        };
        std::fs::create_dir_all(&directory).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port().to_string();
        let fill = |text: &str| text.replace("%PORT%", &port).replace("%HOME%", &directory);

        write_files(case, &directory, fill);
        let pairs = |json: &Json| -> Vec<(String, String)> {
            let pairs = json.as_object().into_iter().flatten();
            pairs
                .map(|(name, value)| (name.clone(), fill(value.as_str().unwrap())))
                .collect()
        };
        let mut variables = pairs(&case["variables"]);
        let home_variable = if cfg!(windows) { "APPDATA" } else { "HOME" };
        variables.push((home_variable.to_owned(), home.path().display().to_string()));
        let mut params = PhpArray::new();
        for (key, value) in pairs(&case["params"]) {
            params.insert(Key::from(key.as_str()), Value::from(value.as_str()));
        }
        let (info, prefix) = if case["driver"] == "pdo_pgsql" {
            (pdo_pgsql::conn_info(&params), "SQLSTATE[08006] [7] ")
        } else {
            let prefix = "pg_connect(): Unable to connect to PostgreSQL server: ";
            #[cfg(feature = "pgsql")]
            let info = crate::driver::pgsql::conn_info(&params);
            #[cfg(not(feature = "pgsql"))]
            return;
            #[cfg(feature = "pgsql")]
            (info, prefix)
        };

        let info = info.unwrap();
        let stop = AtomicBool::new(false);
        let (error, seen) = std::thread::scope(|scope| {
            let server = scope.spawn(|| {
                let sockets = listener.incoming().map(Result::unwrap);
                sockets
                    .take_while(|_| !stop.load(Ordering::SeqCst))
                    .filter_map(serve)
                    .collect::<Vec<_>>()
            });
            let environment = |name: &str| {
                let variable = variables.iter().find(|(variable, _)| variable == name);
                variable.map(|(_, value)| value.clone())
            };
            let connection = PgConn::connect_with(&info, Mode::Blocking, &environment);
            let error = complete(connection).unwrap_err();
            stop.store(true, Ordering::SeqCst);
            drop(TcpStream::connect(("127.0.0.1", port.parse().unwrap())).unwrap());
            (error, server.join().unwrap())
        });

        let user = operating_system_user();
        let expected: Vec<_> = case["result"]["connections"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|connection| !connection["startup"].is_null())
            .map(|connection| {
                let startup = connection["startup"].as_array().unwrap().iter();
                let parameters: Vec<_> = startup
                    .map(|pair| {
                        let value = pair[1].as_str().unwrap();
                        // The recorder runs as root.
                        let value = if value == "root" { &user } else { value };
                        (pair[0].as_str().unwrap().to_owned(), value.to_owned())
                    })
                    .collect();
                (
                    parameters,
                    connection["password"].as_str().map(str::to_owned),
                )
            })
            .collect();
        assert_eq!(seen, expected, "{name}");
        let message = case["result"]["message"].as_str().unwrap();
        let mut message = fill(message.strip_prefix(prefix).unwrap());
        if cfg!(windows) {
            message = message.replace(".pgpass", "pgpass.conf");
        }
        // The text for a name without an address is the system's.
        let normal = |text: &str| {
            let lines = text.trim_end().lines();
            let lines = lines.map(|line| match line.split_once("\" to address: ") {
                Some((name, _)) => name,
                None => line,
            });
            lines.collect::<Vec<_>>().join("\n")
        };
        assert_eq!(normal(&error.message), normal(&message), "{name}");
    }

    #[test]
    fn connects_as_libpq_does() {
        let vectors: Json = serde_json::from_str(VECTORS).unwrap();
        let cases = vectors["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 102);
        for case in cases {
            // Windows has no such permissions.
            if cfg!(unix) || case["name"] != "password file that others can read" {
                replay(case);
            }
        }
    }
}

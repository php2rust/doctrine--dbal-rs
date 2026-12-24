# mysql 28.0.4, patched for php2rust

A copy of the published `mysql` crate 28.0.4 (rust-mysql-simple, MIT or
Apache-2.0, see LICENSE-MIT and LICENSE-APACHE), used as a
path dependency in the workspace's Cargo.toml. An application that uses this
repository by git gets it too, which a `[patch.crates-io]` table does not give.

Two changes, in `src/conn/mod.rs` (marked `php2rust:`). The first is the
`sha256_password` authentication plugin, which mysqlnd (PHP's `pdo_mysql`)
supports and the published crate refuses (`UnknownAuthPlugin`). MySQL 8.4
switches to it, for example, for a user that does not exist, where PHP
gets `Access denied` (1045). Over TCP without TLS the client asks for the
server's public key and sends the password encrypted with it, as the crate
already does for `caching_sha2_password`; over TLS or a socket it sends the
password in clear.

The second is the error that MySQL 8.4 sends before it closes an idle
connection (4031, `wait_timeout`). Its packet has the sequence id of no
command, for which the published crate gives `PacketsOutOfSync`. mysqlnd
reports the server's error, and so does this copy.

To drop the patch, remove `path` from the dependency and delete this
directory.

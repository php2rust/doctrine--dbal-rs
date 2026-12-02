# mysql 28.0.4, patched for php2rust

A copy of the published `mysql` crate 28.0.4 (rust-mysql-simple, MIT or
Apache-2.0, see LICENSE-MIT and LICENSE-APACHE), used through
`[patch.crates-io]` in the workspace's Cargo.toml.

The one change, in `src/conn/mod.rs` (marked `php2rust:`): the
`sha256_password` authentication plugin, which mysqlnd (PHP's `pdo_mysql`)
supports and the published crate refuses (`UnknownAuthPlugin`). MySQL 8.4
switches to it, for example, for a user that does not exist, where PHP
gets `Access denied` (1045). Over TCP without TLS the client asks for the
server's public key and sends the password encrypted with it, as the crate
already does for `caching_sha2_password`; over TLS or a socket it sends the
password in clear.

To drop the patch, remove the `[patch.crates-io]` entry and this directory.

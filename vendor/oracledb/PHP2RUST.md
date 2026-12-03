# oracledb 26.0.0-beta.6, patched for php2rust

A copy of the published `oracledb` crate 26.0.0-beta.6 (UPL-1.0 or
Apache-2.0, see LICENSE.txt and NOTICE.txt): its `src/` (without
`src/bin/`), `doc/` text, manifest and README, used through
`[patch.crates-io]` in the workspace's Cargo.toml. The manifest lost its
binary, example and test targets and its dev-dependencies (their files are
not copied).

The changes, each marked `php2rust:`:

- `Cargo.toml`, `src/transport.rs`: rustls runs on `ring`, not
  `aws-lc-rs`, whose build needs CMake and NASM on Windows.
- `src/ora_type/timestamp.rs`: `OracleTimestamp::tz_offset_minutes()`, the
  offset a TIMESTAMP WITH TIME ZONE value was stored with. The published
  crate gives the value in UTC only; PHP's oci8 and pdo_oci give it at its
  own offset (`2020-01-02 03:04:05 +02:00`).
- `src/lob.rs`: `Lob` binds as its locator (`ToBuf`, `ToDbValue`), as
  python-oracledb's thin mode binds one: oci8 binds a temporary `BLOB` for
  `OCI_B_BLOB`, `pdo_oci` an empty one for `PDO::PARAM_LOB`.
- `src/response/error_info.rs`: a server error message loses only its
  closing line break, not other trailing spaces, as OCI gives it
  (`ORA-01438: ... for column `).

To drop the patch, remove the `[patch.crates-io]` entry and this directory.

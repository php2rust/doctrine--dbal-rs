# tiberius 0.13.0, patched for php2rust

A copy of the published `tiberius` crate 0.13.0 (MIT or Apache-2.0, see
LICENSE-MIT.txt and LICENSE-APACHE.txt): its `src/`, manifest and README,
used through `[patch.crates-io]` in the workspace's Cargo.toml. The
manifest lost its example and test targets and its dev-dependencies (their
files are not copied).

The changes, each marked `php2rust:`:

- `src/tds/stream/query.rs`, `src/tds/codec/token/token_done.rs`:
  `QueryStream` also yields `QueryItem::Done { rows, error, proc }` for
  each DONE, DONEINPROC and DONEPROC token (the row count when the server
  sent one), `QueryItem::Message` for each error and info token and
  `QueryItem::ReturnValue` for each RETURNVALUE token, in the order the
  server sent them. PHP's sqlsrv and pdo_sqlsrv (ODBC) give the rows
  affected by each statement (`sqlsrv_rows_affected()`), every message of a
  batch (`sqlsrv_errors()`) and the handle of a prepared statement; the
  published stream drops them.
- `src/client.rs`: `batch()` (a SQL batch whose stream starts at the first
  token), `prep_exec()` and `unprepare()` (the `sp_prepexec` and
  `sp_unprepare` calls ODBC makes for a prepared statement) and
  `in_transaction()` (whether the server reported an open transaction).
- `src/tds/codec/column_data/money.rs`: `MONEY` and `SMALLMONEY` decode as
  an exact `Numeric` with scale 4 (ODBC gives their exact text), not `f64`.

To drop the patch, remove the `[patch.crates-io]` entry and this directory.

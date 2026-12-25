# Instructions for agents

This repository ports doctrine/dbal to Rust, behaviour for behaviour.

## Per-file loop

1. Port one PHP file at a time. Read the whole file and its tests first.
   Each Rust module's first doc lines name the PHP file it ports
   (`//! Upstream: src/X.php`); `scripts/sources.sh` builds
   `parity/sources.tsv` from those lines. Then run
   `python scripts/classes.py sync`.
2. Port the upstream tests in the same change, with the same names and
   assertions, and mark them `ported` in `parity/doctrine/dbal.tsv`.
   Record vectors from real PHP for what tests leave open (a recorder in
   `oracle/recorders/`, a target in `scripts/record.sh`).
3. Update the crate README's contract table. Nothing outside it is claimed.

## Rules

- No PHP source code (php-src) in this repository. doctrine/dbal's source
  and tests (MIT) are the specification. PHP's own behaviour belongs in
  php2rs-compatibility-tools (its module `value`), learned from the oracle.
- Copy behaviour, not style. Use upstream's message texts; never reword
  one. If PHP's behaviour cannot be kept, stop and ask the owner.
- SQL through the driver crates (rusqlite, sqlx) with bound parameters
  only. No `unsafe`, except in `driver/pdo_sqlite/math_functions.rs` (the
  `SQLite` math functions that PHP's `pdo_sqlite` has, registered through
  the C API) and `driver/pdo_sqlite/column_names.rs` (column names as
  bytes, which rusqlite does not give). No `unwrap`/`expect` on anything from a database, a file or
  the network.
- Keep `publish = false` until the owner decides to publish.
- Run `python scripts/port_check.py` before a push: `cargo +nightly fmt
  --check`, clippy `-D warnings` without and with `--all-features`, `cargo
  test --workspace --all-features`, the script tests and the sources,
  parity and classes checks (it reuses `dev_check.py full`). There is no
  hosted CI; do not add GitHub workflows. Tests must also build on Windows.
- Small commits named after the PHP file (`feat(Connection.php): ...`).
- Keep the MIT licence and the Doctrine Project's copyright line. No
  wording that suggests Doctrine endorses this work.

## Binary files

Never add or commit binary files. No exceptions.

This rule covers all tracked files, including executables, libraries, build
output, archives, databases, raster images, fonts, media, and test fixtures.
Use text SVG source for icons. Generate binary test data from source during
tests and keep the generated files ignored. Do not use Git LFS or encode a
binary file merely to bypass this rule.

The rule applies to repository contents. Local builds and tests may create
ignored binary output; never stage or commit that output.


#!/usr/bin/env bash
# The live TLS tests (tests/tls_vectors.rs), in a container in the network
# of the servers of scripts/servers/tls/compose.yaml:
#
#   docker compose -f scripts/servers/tls/compose.yaml up -d --wait
#   scripts/tls-tests.sh
#   docker compose -f scripts/servers/tls/compose.yaml down -v
#
# DBAL_TLS_IMAGE is an image with the Rust toolchain and what the crate's
# features link to; DBAL_TLS_ARGS are more arguments of `docker run`, such
# as volumes for the build and for Cargo's downloads.
set -euo pipefail
export MSYS_NO_PATHCONV=1
root=$(cd "$(dirname "$0")/.." && (pwd -W 2>/dev/null || pwd))
# shellcheck disable=SC2086
exec docker run --rm --network container:dbal-tls-net-1 \
    -v "$root:/dbal:ro" -v dbal-tls_certs:/certs:ro -w /dbal \
    -e DBAL_TEST_TLS_CERTS=/certs ${DBAL_TLS_ARGS:-} \
    "${DBAL_TLS_IMAGE:-rust:1}" \
    cargo test --locked --features pgsql,pdo_mysql,mysqli --test integration tls_vectors "$@"

#!/usr/bin/env bash
# Record test vectors from real PHP and doctrine/dbal (the oracle in
# oracle/, Docker) into tests/data/.
#
#   scripts/record.sh dbal             tests/data/php.json (providers, SQL\Parser, ExpandArrayParameters, Query\QueryBuilder, date vectors)
#   scripts/record.sh dbal-connection  tests/data/connection.json (pdo_sqlite behaviour, SQLitePlatform SQL and DDL, DsnParser/DriverManager providers)
#   scripts/record.sh dbal-mysql-schema tests/data/mysql_schema.json (MySQLSchemaManager and MySQLMetadataProvider over a scripted driver)
#   scripts/record.sh dbal-pgsql-schema tests/data/postgresql_schema.json (PostgreSQLSchemaManager and PostgreSQLMetadataProvider over a scripted driver)
#   scripts/record.sh dbal-sqlite3     tests/data/sqlite3.json (the sqlite3 driver: the connection cases and the SQLite3 extension)
#   scripts/record.sh dbal-pdo-mysql   tests/data/pdo_mysql.json (pdo_mysql on live MySQL 8.4 and MariaDB 11.4, keyed "mysql"/"mariadb")
#   scripts/record.sh dbal-pdo-attributes tests/data/pdo_attributes.json (driverOptions of the PDO drivers on SQLite, PostgreSQL, MySQL and MariaDB)
#   scripts/record.sh dbal-mysqli      tests/data/mysqli.json (mysqli on the same servers, keyed the same way)
#   scripts/record.sh dbal-mysql-charset tests/data/mysql_charset.json (mysqlnd's character sets on live MySQL 8.4: their names and quote() in each)
#   scripts/record.sh dbal-mysql-charset-c-api tests/data/mysql_charset_c_api.json (gb18030 in the MySQL C library; needs Python's mysqlclient on this computer, see the recorder; not part of "all")
#   scripts/record.sh dbal-pgsql       tests/data/pgsql.json (the pgsql extension on live PostgreSQL 17)
#   scripts/record.sh dbal-pgsql-notify tests/data/pgsql_notify.json (LISTEN/NOTIFY and pg_send_query() on the same server)
#   scripts/record.sh dbal-pgsql-quote tests/data/pgsql_quote.json (quote() in each encoding on the same server)
#   scripts/record.sh dbal-pgsql-environment tests/data/pgsql_environment.json (the PG* variables, service files and password files; no server)
#   scripts/record.sh dbal-sqlsrv      tests/data/sqlsrv.json (sqlsrv and pdo_sqlsrv on live SQL Server 2022, keyed by driver)
#   scripts/record.sh dbal-db2         tests/data/db2.json (ibm_db2 on live Db2 11.5)
#   scripts/record.sh dbal-oci         tests/data/oci.json (oci8 and pdo_oci on live Oracle Database 23 Free, keyed by driver)
#   scripts/record.sh dbal-tls         tests/data/tls.json (the PostgreSQL and MySQL drivers on the TLS servers of scripts/servers/tls/compose.yaml)
#   scripts/record.sh all              all of them
#
# Run scripts/fetch-upstream.sh first: the recorders load doctrine/dbal and
# its tests from upstream/doctrine/dbal.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
export MSYS_NO_PATHCONV=1

if [[ ! -d upstream/doctrine/dbal ]]; then
    echo "upstream/doctrine/dbal is not fetched: run scripts/fetch-upstream.sh" >&2
    exit 1
fi

oracle() { docker compose -f oracle/compose.yaml run --rm -T "${oracle_env[@]}" php "$@"; }
oracle_env=()

# The server of the pgsql vectors, as the oracle container reaches it
# (README.md starts it on the host on 5432).
DBAL_RECORD_PGSQL_URL=${DBAL_RECORD_PGSQL_URL:-postgres://postgres:postgres@host.docker.internal:5432/doctrine_tests}

# The servers of the pdo_mysql vectors, as the oracle container reaches
# them (README.md starts them on the host: MySQL on 3306, MariaDB on 3307).
DBAL_RECORD_MYSQL_URL=${DBAL_RECORD_MYSQL_URL:-mysql://root:root@host.docker.internal:3306/doctrine_tests}
DBAL_RECORD_MARIADB_URL=${DBAL_RECORD_MARIADB_URL:-mysql://root:root@host.docker.internal:3307/doctrine_tests}

# record_pdo_mysql OUT [RECORDER]: run the pdo_mysql recorder (or RECORDER)
# on MySQL and on MariaDB and write both, keyed by the server each one
# reports, to OUT.
record_pdo_mysql() {
    local out=$1 recorder=${2:-doctrine_dbal_pdo_mysql.php} url tmp
    mkdir -p oracle/out "$(dirname "$out")"
    local parts=()
    for url in "$DBAL_RECORD_MYSQL_URL" "$DBAL_RECORD_MARIADB_URL"; do
        tmp=$(mktemp -p oracle/out)
        oracle_env=(-e "DBAL_TEST_MYSQL_URL=$url")
        oracle "oracle/recorders/$recorder" > "$tmp"
        parts+=("$tmp")
    done
    oracle_env=()
    python - "$out" "${parts[@]}" <<'PY'
import json, sys
out = {}
for path in sys.argv[2:]:
    with open(path, encoding="utf-8") as f:
        data = json.load(f)
    out[data.pop("server")] = data
if sorted(out) != ["mariadb", "mysql"]:
    sys.exit(f"expected a mysql and a mariadb recording, got {sorted(out)}")
with open(sys.argv[1], "w", encoding="utf-8", newline="\n") as f:
    json.dump(out, f, indent=4, ensure_ascii=False)
    f.write("\n")
PY
    rm -f "${parts[@]}"
    echo "written to $out"
}

# record_pdo_attributes OUT: the driverOptions of the PDO drivers on SQLite
# and on the PostgreSQL, MySQL and MariaDB servers above, keyed by server.
# The two MySQL servers need the setting local_infile.
record_pdo_attributes() {
    local out=$1 server
    mkdir -p oracle/out "$(dirname "$out")"
    for server in "sqlite=" "pgsql=$DBAL_RECORD_PGSQL_URL" "mysql=$DBAL_RECORD_MYSQL_URL" "mariadb=$DBAL_RECORD_MARIADB_URL"; do
        oracle_env=(-e "DBAL_TEST_URL=${server#*=}")
        oracle oracle/recorders/doctrine_dbal_pdo_attributes.php "${server%%=*}" > "oracle/out/pdo_attributes_${server%%=*}"
    done
    oracle_env=()
    python - "$out" <<'PY'
import json, os, sys
out = {}
for server in ("sqlite", "pgsql", "mysql", "mariadb"):
    path = f"oracle/out/pdo_attributes_{server}"
    with open(path, encoding="utf-8") as f:
        out[server] = json.load(f)
    os.remove(path)
with open(sys.argv[1], "w", encoding="utf-8", newline="\n") as f:
    f.write("{\n" + ",\n".join(
        json.dumps(server) + ": [\n" + ",\n".join(json.dumps(case, ensure_ascii=False) for case in cases) + "\n]"
        for server, cases in out.items()) + "\n}\n")
PY
    echo "written to $out"
}

# The SQL Server of the sqlsrv vectors, as the oracle container reaches it
# (scripts/servers/compose.yaml starts it on the host on 1433).
DBAL_RECORD_SQLSRV_URL=${DBAL_RECORD_SQLSRV_URL:-sqlsrv://sa:Doctrine2018@host.docker.internal:1433/doctrine_tests}

# The Oracle of the oci vectors, as the oracle container reaches it
# (scripts/servers/compose.yaml starts it on the host on 1521), as a user
# of the recorder's own, made again for each recording.
DBAL_RECORD_OCI_URL=${DBAL_RECORD_OCI_URL:-oci8://doctrine_vectors:oracle@host.docker.internal:1521/FREEPDB1}

# The Db2 of the ibm_db2 vectors, as the oracle container reaches it
# (scripts/servers/compose.yaml starts it on the host on 50000).
DBAL_RECORD_DB2_URL=${DBAL_RECORD_DB2_URL:-ibm-db2://db2inst1:Doctrine2018@host.docker.internal:50000/doctrine}

# record_drivers OUT RECORDER URL_VAR URL DRIVER_VAR DRIVER...: run the
# recorder once per driver and write the recordings, keyed by driver, to
# OUT.
record_drivers() {
    local out=$1 recorder=$2 url_var=$3 url=$4 driver_var=$5 driver tmp
    shift 5
    mkdir -p oracle/out "$(dirname "$out")"
    local parts=()
    for driver in "$@"; do
        tmp=$(mktemp -p oracle/out)
        oracle_env=(-e "$url_var=$url" -e "$driver_var=$driver")
        oracle "oracle/recorders/$recorder" > "$tmp"
        parts+=("$tmp")
    done
    oracle_env=()
    python - "$out" "${parts[@]}" <<'PY'
import json, sys
out = {}
for path in sys.argv[2:]:
    with open(path, encoding="utf-8") as f:
        data = json.load(f)
    out[data.pop("driver")] = data
with open(sys.argv[1], "w", encoding="utf-8", newline="\n") as f:
    json.dump(out, f, indent=4, ensure_ascii=False)
    f.write("\n")
PY
    rm -f "${parts[@]}"
    echo "written to $out"
}

# record_sqlsrv OUT: the sqlsrv recorder with the sqlsrv and the pdo_sqlsrv
# driver.
record_sqlsrv() {
    record_drivers "$1" doctrine_dbal_sqlsrv.php DBAL_TEST_SQLSRV_URL "$DBAL_RECORD_SQLSRV_URL" DBAL_RECORD_SQLSRV_DRIVER sqlsrv pdo_sqlsrv
}

# record_oci OUT: the oci recorder with the oci8 and the pdo_oci driver.
record_oci() {
    # The test user made again, in a process of its own (see the recorder).
    oracle_env=(-e "DBAL_TEST_OCI_URL=$DBAL_RECORD_OCI_URL" -e DBAL_RECORD_OCI_RESET=1)
    oracle oracle/recorders/doctrine_dbal_oci.php
    oracle_env=()
    record_drivers "$1" doctrine_dbal_oci.php DBAL_TEST_OCI_URL "$DBAL_RECORD_OCI_URL" DBAL_RECORD_OCI_DRIVER oci8 pdo_oci
}

# record_tls OUT: the TLS recorder, in the network of the TLS servers.
record_tls() {
    mkdir -p oracle/out
    docker compose -f scripts/servers/tls/compose.yaml run --rm -T php \
        oracle/recorders/doctrine_dbal_tls.php > oracle/out/tls.json 2> oracle/out/tls.err < /dev/null
    python -c 'import json,sys; json.load(open(sys.argv[1], encoding="utf-8"))' oracle/out/tls.json
    mv oracle/out/tls.json "$1"
    echo "written to $1"
}

# record RECORDER OUT: run RECORDER, check that it wrote JSON, move it to OUT.
record() {
    local recorder=$1 out=$2 tmp
    mkdir -p oracle/out "$(dirname "$out")"
    tmp=$(mktemp -p oracle/out)
    oracle "oracle/recorders/$recorder" > "$tmp"
    python -c 'import json,sys; json.load(open(sys.argv[1], encoding="utf-8"))' "$tmp"
    mv "$tmp" "$out"
    echo "written to $out"
}

# record_mysql_charset OUT: the character set recorder, on the MySQL
# server of the pdo_mysql vectors.
record_mysql_charset() {
    oracle_env=(-e "DBAL_TEST_MYSQL_URL=$DBAL_RECORD_MYSQL_URL")
    record doctrine_dbal_mysql_charset.php "$1"
    oracle_env=()
}

# The MySQL server of the C library's vectors, as this computer reaches
# it (the recorder does not run in the oracle container).
DBAL_RECORD_MYSQL_HOST_URL=${DBAL_RECORD_MYSQL_HOST_URL:-mysql://root:root@127.0.0.1:3306/doctrine_tests}

# record_mysql_charset_c_api OUT: the recorder of the MySQL C library, on
# this computer.
record_mysql_charset_c_api() {
    local out=$1 tmp
    mkdir -p oracle/out "$(dirname "$out")"
    tmp=$(mktemp -p oracle/out)
    DBAL_TEST_MYSQL_URL=$DBAL_RECORD_MYSQL_HOST_URL python oracle/recorders/mysql_charset_c_api.py > "$tmp"
    python -c 'import json,sys; json.load(open(sys.argv[1], encoding="utf-8"))' "$tmp"
    mv "$tmp" "$out"
    echo "written to $out"
}

data=tests/data

case "${1:-}" in
    dbal) record doctrine_dbal.php "$data/php.json" ;;
    dbal-connection) record doctrine_dbal_connection.php "$data/connection.json" ;;
    dbal-mysql-schema) record doctrine_dbal_mysql_schema.php "$data/mysql_schema.json" ;;
    dbal-pgsql-schema) record doctrine_dbal_postgresql_schema.php "$data/postgresql_schema.json" ;;
    dbal-sqlite3) record doctrine_dbal_sqlite3.php "$data/sqlite3.json" ;;
    dbal-pdo-mysql) record_pdo_mysql "$data/pdo_mysql.json" ;;
    dbal-pdo-attributes) record_pdo_attributes "$data/pdo_attributes.json" ;;
    dbal-mysqli) record_pdo_mysql "$data/mysqli.json" doctrine_dbal_mysqli.php ;;
    dbal-mysql-charset) record_mysql_charset "$data/mysql_charset.json" ;;
    dbal-mysql-charset-c-api) record_mysql_charset_c_api "$data/mysql_charset_c_api.json" ;;
    dbal-pgsql) oracle_env=(-e "DBAL_TEST_PGSQL_URL=$DBAL_RECORD_PGSQL_URL"); record doctrine_dbal_pgsql.php "$data/pgsql.json" ;;
    dbal-pgsql-notify) oracle_env=(-e "DBAL_TEST_PGSQL_URL=$DBAL_RECORD_PGSQL_URL"); record doctrine_dbal_pgsql_notify.php "$data/pgsql_notify.json" ;;
    dbal-pgsql-quote) oracle_env=(-e "DBAL_TEST_PGSQL_URL=$DBAL_RECORD_PGSQL_URL"); record doctrine_dbal_pgsql_quote.php "$data/pgsql_quote.json" ;;
    dbal-pgsql-environment) record doctrine_dbal_pgsql_environment.php "$data/pgsql_environment.json" ;;
    dbal-sqlsrv) record_sqlsrv "$data/sqlsrv.json" ;;
    dbal-oci) record_oci "$data/oci.json" ;;
    dbal-db2) oracle_env=(-e "DBAL_TEST_DB2_URL=$DBAL_RECORD_DB2_URL"); record doctrine_dbal_db2.php "$data/db2.json" ;;
    dbal-tls) record_tls "$data/tls.json" ;;
    all) record_tls "$data/tls.json"; record_pdo_attributes "$data/pdo_attributes.json"; record_sqlsrv "$data/sqlsrv.json"; record_oci "$data/oci.json"; oracle_env=(-e "DBAL_TEST_DB2_URL=$DBAL_RECORD_DB2_URL"); record doctrine_dbal_db2.php "$data/db2.json"; oracle_env=(); record doctrine_dbal.php "$data/php.json"; record doctrine_dbal_connection.php "$data/connection.json"; record doctrine_dbal_mysql_schema.php "$data/mysql_schema.json"; record doctrine_dbal_postgresql_schema.php "$data/postgresql_schema.json"; record doctrine_dbal_sqlite3.php "$data/sqlite3.json"; record doctrine_dbal_pgsql_environment.php "$data/pgsql_environment.json"; record_pdo_mysql "$data/pdo_mysql.json"; record_pdo_mysql "$data/mysqli.json" doctrine_dbal_mysqli.php; record_mysql_charset "$data/mysql_charset.json"; oracle_env=(-e "DBAL_TEST_PGSQL_URL=$DBAL_RECORD_PGSQL_URL"); record doctrine_dbal_pgsql.php "$data/pgsql.json"; record doctrine_dbal_pgsql_notify.php "$data/pgsql_notify.json"; record doctrine_dbal_pgsql_quote.php "$data/pgsql_quote.json" ;;
    *) echo "usage: scripts/record.sh dbal|dbal-connection|dbal-mysql-schema|dbal-pgsql-schema|dbal-sqlite3|dbal-pdo-mysql|dbal-pdo-attributes|dbal-mysqli|dbal-mysql-charset|dbal-mysql-charset-c-api|dbal-pgsql|dbal-pgsql-notify|dbal-pgsql-quote|dbal-pgsql-environment|dbal-sqlsrv|dbal-oci|dbal-db2|dbal-tls|all" >&2; exit 2 ;;
esac

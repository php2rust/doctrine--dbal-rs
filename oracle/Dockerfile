# The PHP oracle: the PHP version the recorded vectors come from, with
# pdo_sqlite for the Connection recorder, pdo_mysql and mysqli for the
# MySQL drivers, pgsql and pdo_pgsql for the PgSQL drivers, sqlsrv and pdo_sqlsrv (on
# Microsoft's ODBC Driver 18) for SQL Server, oci8 and pdo_oci (on Oracle
# Instant Client) for Oracle and ibm_db2 (on IBM's CLI driver) for Db2.
# Recording and comparison only; never deployed.
FROM php:8.4.27-cli-bookworm

RUN apt-get update \
    && apt-get install -y --no-install-recommends libicu-dev libsqlite3-dev libpq-dev \
        curl gnupg unzip unixodbc-dev libaio1 \
    && docker-php-ext-install intl pdo_sqlite pdo_mysql mysqli pgsql \
    && rm -rf /var/lib/apt/lists/*

# SQL Server: Microsoft's ODBC Driver 18 and the sqlsrv extensions.
RUN curl -fsSL https://packages.microsoft.com/keys/microsoft.asc \
        | gpg --dearmor -o /usr/share/keyrings/microsoft-prod.gpg \
    && echo "deb [arch=amd64 signed-by=/usr/share/keyrings/microsoft-prod.gpg] https://packages.microsoft.com/debian/12/prod bookworm main" \
        > /etc/apt/sources.list.d/mssql-release.list \
    && apt-get update \
    && ACCEPT_EULA=Y apt-get install -y --no-install-recommends msodbcsql18 \
    && pecl install sqlsrv pdo_sqlsrv \
    && docker-php-ext-enable sqlsrv pdo_sqlsrv \
    && rm -rf /var/lib/apt/lists/* /tmp/pear

# Oracle: Instant Client, oci8 and pdo_oci (both in PECL since PHP 8.4).
RUN mkdir -p /opt/oracle && cd /opt/oracle \
    && curl -fsSLo basic.zip https://download.oracle.com/otn_software/linux/instantclient/instantclient-basiclite-linuxx64.zip \
    && curl -fsSLo sdk.zip https://download.oracle.com/otn_software/linux/instantclient/instantclient-sdk-linuxx64.zip \
    && unzip -q basic.zip && unzip -q -o sdk.zip && rm basic.zip sdk.zip \
    && ln -s /opt/oracle/instantclient_* /opt/oracle/instantclient \
    && echo /opt/oracle/instantclient > /etc/ld.so.conf.d/oracle.conf && ldconfig \
    && echo "instantclient,/opt/oracle/instantclient" | pecl install oci8 \
    && echo "instantclient,/opt/oracle/instantclient" | pecl install pdo_oci \
    && docker-php-ext-enable oci8 pdo_oci \
    && rm -rf /tmp/pear

# Db2: IBM's CLI driver and ibm_db2.
RUN cd /opt \
    && curl -fsSLo cli.tar.gz https://github.com/ibmdb/db2drivers/raw/refs/heads/main/clidriver/v11.5.9/linuxx64_odbc_cli.tar.gz \
    && tar xzf cli.tar.gz && rm cli.tar.gz \
    && echo /opt/clidriver/lib > /etc/ld.so.conf.d/db2.conf && ldconfig \
    && echo /opt/clidriver | IBM_DB_HOME=/opt/clidriver pecl install ibm_db2 \
    && docker-php-ext-enable ibm_db2 \
    && rm -rf /tmp/pear

# pdo_pgsql, for the TLS recorder.
RUN docker-php-ext-install pdo_pgsql

# /work is this repository (read-only); recorders load doctrine/dbal from
# /work/upstream/doctrine/dbal (scripts/fetch-upstream.sh).
WORKDIR /work
ENTRYPOINT ["php", "-d", "display_errors=stderr"]

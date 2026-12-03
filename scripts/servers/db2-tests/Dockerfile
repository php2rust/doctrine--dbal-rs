# The container the ibm_db2 tests build and run in (README.md, "Live Db2
# tests"). The driver speaks to Db2 through IBM's CLI as an ODBC driver
# (odbc-api), and the CLI that odbc-api can use (libdb2o.so, 64-bit
# lengths) ships only with a Db2 server install, which also needs a client
# instance: so the image is Db2's own, with a client instance and Rust.
FROM icr.io/db2_community/db2:11.5.8.0
RUN useradd -m dbcli \
    && /opt/ibm/db2/V11.5/instance/db2icrt -s client dbcli \
    && ln -s /opt/ibm/db2/V11.5/lib64/libdb2o.so /usr/local/lib/libodbc.so \
    && mkdir /target && chown dbcli /target
USER dbcli
ENV RUSTUP_HOME=/home/dbcli/.rustup CARGO_HOME=/home/dbcli/.cargo PATH=/home/dbcli/.cargo/bin:$PATH \
    RUSTFLAGS="-L /usr/local/lib" LD_LIBRARY_PATH=/home/dbcli/sqllib/lib64 DB2INSTANCE=dbcli \
    CARGO_TARGET_DIR=/target
# The toolchain of rust-toolchain.toml.
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.100.1 \
    && mkdir -p /home/dbcli/.cargo/registry /home/dbcli/.cargo/git
WORKDIR /work
ENTRYPOINT []

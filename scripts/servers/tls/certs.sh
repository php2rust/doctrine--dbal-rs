#!/usr/bin/env bash
# The certificates of the TLS test servers, made new for each set of
# servers (compose.yaml): into /certs for the servers, and into /out
# (scripts/servers/tls/certs, not in Git) for the clients.
set -euo pipefail
cd "$(mktemp -d)"

# authority NAME: a self-signed certificate authority.
authority() {
    openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj "/CN=dbal test $1" \
        -keyout "$1.key" -out "$1.crt" 2>/dev/null
}

# certificate NAME CN AUTHORITY EXTENSIONS [DATES...]: a certificate.
certificate() {
    local name=$1 cn=$2 authority=$3 extensions=$4
    shift 4
    [ $# -gt 0 ] || set -- -days 3650
    openssl req -newkey rsa:2048 -nodes -subj "/CN=$cn" -keyout "$name.key" -out "$name.csr" 2>/dev/null
    openssl ca -batch -config ca.cnf -name "$authority" -in "$name.csr" -out "$name.crt" -notext \
        -extfile <(printf '%s\n' "$extensions") "$@" 2>/dev/null
}

for authority in ca other-ca; do
    authority "$authority"
    mkdir "$authority.d"
    : > "$authority.d/index.txt"
    echo 1000 > "$authority.d/serial"
    echo 1000 > "$authority.d/crlnumber"
    cat >> ca.cnf <<CONFIG
[$authority]
database = $authority.d/index.txt
serial = $authority.d/serial
crlnumber = $authority.d/crlnumber
new_certs_dir = $authority.d
certificate = $authority.crt
private_key = $authority.key
default_md = sha256
default_crl_days = 3650
policy = policy
unique_subject = no
CONFIG
done
printf '[policy]\ncommonName = supplied\n' >> ca.cnf

server='extendedKeyUsage=serverAuth'
certificate server localhost ca "$server
subjectAltName=DNS:localhost,IP:127.0.0.1"
certificate other-name db.example ca "$server
subjectAltName=DNS:db.example"
certificate expired localhost ca "$server
subjectAltName=DNS:localhost,IP:127.0.0.1" -startdate 20200101000000Z -enddate 20210101000000Z
certificate client cert_user ca 'extendedKeyUsage=clientAuth'
certificate stranger cert_user other-ca 'extendedKeyUsage=clientAuth'

# As the PostgreSQL documentation makes a quick one: signed by itself, the
# host in the common name only.
openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj /CN=db.test \
    -keyout self-signed.key -out self-signed.crt 2>/dev/null

# Without extensions: an X.509 version 1 certificate.
openssl req -newkey rsa:2048 -nodes -subj /CN=db.test -keyout version1.key -out version1.csr 2>/dev/null
openssl x509 -req -in version1.csr -CA ca.crt -CAkey ca.key -set_serial 1 -days 3650 -out version1.crt 2>/dev/null

# A list that revokes nothing, and one that revokes the server.
openssl ca -config ca.cnf -name ca -gencrl -out empty.crl 2>/dev/null
openssl ca -config ca.cnf -name ca -revoke server.crt 2>/dev/null
openssl ca -config ca.cnf -name ca -gencrl -out server.crl 2>/dev/null

# The client's key with a password, in PKCS#1 and as another key.
openssl rsa -aes256 -passout pass:secret -in client.key -out client-encrypted.key 2>/dev/null
openssl rsa -traditional -in client.key -out client-pkcs1.key 2>/dev/null
cat client.crt client.key > client-combined.pem
mkdir capath
cp ca.crt "capath/$(openssl x509 -hash -noout -in ca.crt).0"
cp client.key public.key
for home in home other-home; do mkdir -p "$home/.postgresql"; done
cp ca.crt home/.postgresql/root.crt
cp client.crt home/.postgresql/postgresql.crt
cp client.key home/.postgresql/postgresql.key
cp other-ca.crt other-home/.postgresql/root.crt
echo 'not a certificate' > garbage.pem

rm -rf /certs/* /out/*
for target in /certs /out; do cp -r ./*.crt ./*.key ./*.crl garbage.pem client-combined.pem capath home other-home "$target/"; done
rm /out/ca.key /out/other-ca.key
# The servers read their keys as user 999; libpq wants a private key.
chown -R 999:999 /certs
chmod 600 /certs/*.key /certs/home/.postgresql/*.key
chmod 644 /certs/public.key

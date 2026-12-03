#!/bin/sh
set -eu
cd "$(dirname "$0")"
cargo build --release
install -m 755 target/release/masque-dsr /usr/local/bin/
install -d -m 700 /etc/masque-dsr
install -m 700 net-hook.sh /etc/masque-dsr/vip-hook-v2.sh
install -m 755 vip.py /usr/local/bin/masque-dsr-vip
cd /etc/masque-dsr
umask 077
if [ ! -e host.key ] && [ ! -e host.crt ]; then
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
        -days 365 -subj /CN=masque-dsr-peer -keyout host.key -out host.crt
fi
openssl x509 -in host.crt -noout -fingerprint -sha256

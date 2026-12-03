#!/bin/sh
set -eu

if [ "$(id -u)" -ne 0 ]; then
    echo "Run as root: sudo ./scripts/install.sh" >&2
    exit 1
fi

if ! command -v cargo >/dev/null 2>&1; then
    echo "cargo is required to build this Rust project" >&2
    exit 1
fi

project_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$project_dir"
cargo test --locked
cargo build --release --locked
install -m 0755 target/release/masque-socks-relay /usr/local/bin/masque-socks-relay
install -m 0644 deploy/masque-socks-relay.service /etc/systemd/system/masque-socks-relay.service
systemctl daemon-reload
systemctl enable --now masque-socks-relay.service
systemctl --no-pager --full status masque-socks-relay.service



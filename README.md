# MASQUE SOCKS relay

For the two-server direct-return deployment with 3x-ui on the Netherlands host, see [the DSR setup](dsr/README.md). The DSR client uses the existing MASQUE SOCKS5 gateway directly on Iran (default port 4448). The relay below is a separate optional listener for local applications.

This program exposes a local TCP pass-through for SOCKS5 clients and forwards every byte to an already-running SOCKS5/MASQUE gateway. It does not scan Cloudflare addresses itself. Authentication, remote DNS, MASQUE path selection, health checks, and IP rotation remain owned by the existing gateway at `127.0.0.1:4448`, so there is no duplicate scan or independent path pool.

The default listener is `127.0.0.1:3034`, intended for 3x-ui on the same Iran host.

## Traffic contract

- Client-facing endpoint: `127.0.0.1:3034`
- Existing gateway: `127.0.0.1:4448`
- Protocol: transparent TCP pass-through of the SOCKS5 handshake and stream
- Upload and download: both use the existing gateway
- Source-IP spoofing: not implemented. Arbitrary spoofed source addresses cannot carry a normal bidirectional TCP or QUIC session because replies are routed to the real address owner.

## Build and test

Rust 1.65 or newer is required.

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

## Install on Ubuntu

The installer builds, tests, installs the binary, and starts the systemd service. The existing gateway should already listen on `127.0.0.1:4448`.

```sh
git clone https://github.com/ilioner1/masque-socks-relay.git
cd masque-socks-relay
sudo sh scripts/install.sh
```

Configure the 3x-ui SOCKS outbound with host `127.0.0.1` and port `3034`. Keep SOCKS authentication in the existing upstream configuration; the relay passes the negotiation through unchanged.

## Verify

```sh
systemctl status masque-socks-relay --no-pager
ss -ltnp 'sport = :3034'
curl --socks5-hostname 127.0.0.1:3034 https://api.ipify.org
journalctl -u masque-socks-relay -n 100 --no-pager
```

## Options

```text
--listen HOST:PORT
--upstream HOST:PORT
--connect-timeout-ms NUMBER
--idle-timeout-secs NUMBER
--max-connections NUMBER
```

The systemd unit binds only to loopback by default. Do not bind a no-auth SOCKS pass-through to a public interface.


# MASQUE SOCKS relay

A loopback TCP relay for SOCKS5 CONNECT clients on the Iran gateway. The existing SOCKS5 service owns authentication, DNS, path selection and IP rotation. Both upload and download use that upstream.

## Run

Requires Cargo and Rust 1.63 or newer.

```sh
cargo run --release -- 127.0.0.1:4448
```

In 3x-ui on the same host, select a SOCKS outbound at `127.0.0.1:10990`. If the upstream requires authentication, configure its credentials in the outbound.

With the upstream running, check a connection through the relay:

```sh
curl --socks5-hostname 127.0.0.1:10990 https://example.com/
```

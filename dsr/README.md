# Direct return for one IPv4 TCP inbound

Iran accepts traffic for the advertised service IP and port using Linux IPVS tunneling. A pinned, point-to-point OpenVPN 2.6 TCP connection carries IPIP over the existing SOCKS5 listener on 127.0.0.1:4448. Netherlands terminates the original TCP connection in Xray. Linux replies using the accepted socket's local service address and the provider's return route. Mobile clients use their normal panel profile.

## Network requirements

- The service IPv4 must already be locally assigned on both servers and supported by the Netherlands provider for direct egress. This program checks local assignment. Confirm the provider route separately.
- Use an unused service TCP port on Iran. Do not select SSH, panel management, SOCKS or a production listener for the first test.
- On Netherlands configure an Xray TCP inbound on the service IP and port. Set the profile address to the Iran service IP and preserve the TLS hostname required by the inbound. Set the Xray outbound to the desired Netherlands egress. The SOCKS connection on Iran carries the inter-server transport.
- Linux needs TUN, IPIP, IPVS with the rr scheduler, and nftables. Iran requires IPv4 forwarding. Reserve 10.247.93.1 and .2 for the point-to-point link and the interface names mxdsr0 and mxdsr-inner. Allow the chosen transport TCP port on the Netherlands transport IP from the MASQUE gateway's egress. Host firewalls must permit the tunnel and service traffic. The Netherlands transport address must differ from the service IP.
- Both servers require OpenVPN 2.6+, Rust/Cargo 1.65+, iproute2, ipvsadm, nftables and openssl. Start the existing MASQUE SOCKS gateway on Iran first. If it uses a different local port, run `sudo env MASQUE_SOCKS_PORT=PORT masque-dsr` with the actual port. The DSR client connects directly to that gateway. The transport uses one SOCKS stream; distribution across Cloudflare paths depends on the existing gateway.

## Install on each host (Ubuntu 24.04)

```sh
sudo apt-get update
sudo apt-get install -y cargo openvpn iproute2 ipvsadm nftables openssl
sudo sh dsr/install.sh
```

Record the printed certificate fingerprint on each host. Exchange only the fingerprints using your existing authenticated admin connection. The installer preserves an existing identity. Check the certificate expiry before renewing.

## Run

Start `sudo masque-dsr` on Netherlands first, then on Iran. Select the corresponding role. Enter the same service IP and Xray TCP port on each side, then the **other host's** fingerprint. Enter the Netherlands transport IP and a dedicated TCP port (for example 24443) when prompted. On Netherlands it must be a local bind address. Leave both processes running. Ctrl-C performs normal teardown. An abrupt kill may leave a stale IPVS service or nftables table; inspect before restarting.

## Verify the data path

On Iran inspect `ipvsadm -Ln --stats` and `ip -s link show mxdsr0`. On Netherlands check `ss -ltn` for the inbound and `ip -s link show mxdsr-inner`. Connect a client to the advertised service IP, download a known-size file, and compare before/after interface counters on otherwise idle gateways. Netherlands should show the bulk transfer on public egress. Iran should carry requests, acknowledgments and tunnel overhead. Check provider accounting separately. If the handshake stalls, check each hop and egress permission before moving any live port.

## Change the public service address while running

Install the update on Iran and Netherlands. Stop the old foreground processes cleanly and launch the updated ones once. Subsequent address changes use the existing tunnel and its SOCKS gateway.

Have your provider route every additional service IP to the existing Iran ingress and provision it locally there and on the authorized Netherlands egress. A separately hosted VPS requires no software when its provider moves or routes the IP to the existing ingress. A second IP still routed to that separate VPS does not meet this requirement. Configure Xray on Netherlands to accept the same TCP port on both service addresses.

1. On Netherlands, run `sudo masque-dsr-vip add NEW_IP`; then do the same on Iran.
2. Run `sudo masque-dsr-vip list` on each host. Test a new client connection using NEW_IP, then update the profile address or the DNS record used by clients.
3. After old connections drain, run `sudo masque-dsr-vip remove OLD_IP` on Iran, then on Netherlands. Existing TCP sessions do not migrate between addresses.

The managed address list is saved per host role and TCP port under /etc/masque-dsr. At the next startup enter an active service IP: the address entered in the startup prompt is always enabled. Add and remove are idempotent. Normal tunnel shutdown removes the live forwarding rules.

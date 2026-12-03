#!/bin/bash
# Run as root on a disposable Ubuntu 24.04 CI VM.
set -euo pipefail
tmp=$(mktemp -d)
pids=()
cleanup() {
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for ns in mx-client mx-ir mx-nl; do ip netns del "$ns" || true; done
  ip link del mx-test-br || true
}
trap cleanup EXIT
trap 'ip netns exec mx-ir ipvsadm -Ln --stats; ip -n mx-nl -s link show mxdsr-inner || true; ip netns exec mx-nl nstat -az | grep -E "InErr|NoRoute|Filter|Csum"; cat "$tmp"/*.log || true' ERR
modprobe ip_vs_rr
modprobe ipip
ip link add mx-test-br type bridge
ip link set mx-test-br up
for entry in client:1 ir:2 nl:3; do
  name=${entry%:*}
  id=${entry#*:}
  ns=mx-$name
  ip netns add "$ns"
  ip link add "v-$name" type veth peer name eth0 netns "$ns"
  ip link set "v-$name" master mx-test-br
  ip link set "v-$name" up
  ip -n "$ns" addr add "192.0.2.$id/24" dev eth0
  ip -n "$ns" link set eth0 up
  ip -n "$ns" link set lo up
done
vip=198.51.100.15
for ns in mx-ir mx-nl; do ip -n "$ns" addr add "$vip/32" dev lo; done
ip -n mx-client route add "$vip/32" via 192.0.2.2
ip netns exec mx-ir sysctl -qw net.ipv4.ip_forward=1
# One throwaway certificate in the shared test filesystem.
sh dsr/install.sh
fp=$(openssl x509 -in /etc/masque-dsr/host.crt -noout -fingerprint -sha256 | cut -d= -f2)
head -c 4194304 /dev/urandom > "$tmp/blob"
ip netns exec mx-nl python3 -m http.server 18888 --bind "$vip" --directory "$tmp" >"$tmp/http.log" 2>&1 &
pids+=($!)
ip netns exec mx-ir microsocks -i 127.0.0.1 -p 4448 >"$tmp/socks.log" 2>&1 &
pids+=($!)
for pair in netherlands:mx-nl iran:mx-ir; do
  role=${pair%:*}
  ns=${pair#*:}
  printf '%s\n' "$role" "$vip" 18888 "$fp" 192.0.2.3:24443 |
    ip netns exec "$ns" /usr/local/bin/masque-dsr >"$tmp/$role.log" 2>&1 &
  pids+=($!)
done
for i in {1..30}; do
  if grep -q 'Initialization Sequence Completed' "$tmp/iran.log"; then break; fi
  sleep 1
done
grep -q 'Initialization Sequence Completed' "$tmp/iran.log"
for ns in mx-client mx-ir mx-nl; do
  ip netns exec "$ns" tcpdump -l -nn -i any -c 100 'ip proto 4 or tcp port 18888 or icmp' > "$tmp/$ns.log" 2>&1 &
  pids+=($!)
done
sleep 1
before=$(ip netns exec mx-ir cat /sys/class/net/eth0/statistics/tx_bytes)
ip netns exec mx-client curl --noproxy '*' -fsS --max-time 25 "http://$vip:18888/blob" > "$tmp/download"
cmp "$tmp/blob" "$tmp/download"
after=$(ip netns exec mx-ir cat /sys/class/net/eth0/statistics/tx_bytes)
echo "Iran transmitted $((after-before)) bytes during a 4 MiB download"
test "$((after-before))" -lt 1048576

# Provision a second service address and listener, then reuse the existing tunnel.
nextvip=198.51.100.16
if ip netns exec mx-nl masque-dsr-vip add "$nextvip"; then exit 1; fi
for ns in mx-nl mx-ir; do
  ip -n "$ns" addr add "$nextvip/32" dev lo
  ip netns exec "$ns" masque-dsr-vip add "$nextvip"
  ip netns exec "$ns" masque-dsr-vip add "$nextvip"
  ip netns exec "$ns" masque-dsr-vip list | grep -Fx "$nextvip"
done
ip -n mx-client route add "$nextvip/32" via 192.0.2.2
ip netns exec mx-nl python3 -m http.server 18888 --bind "$nextvip" --directory "$tmp" >"$tmp/http2.log" 2>&1 &
pids+=($!)
for addr in "$nextvip" "$vip"; do
  ip netns exec mx-client curl --retry 4 --retry-connrefused --noproxy '*' -fsS --max-time 10 "http://$addr:18888/blob" > "$tmp/download"
  cmp "$tmp/blob" "$tmp/download"
done
for ns in mx-ir mx-nl; do
  ip netns exec "$ns" masque-dsr-vip remove "$vip"
  ip netns exec "$ns" masque-dsr-vip remove "$vip"
  if ip netns exec "$ns" masque-dsr-vip remove "$nextvip"; then exit 1; fi
done
if ip netns exec mx-client curl --noproxy '*' -fsS --max-time 2 "http://$vip:18888/blob" -o /dev/null; then exit 1; fi
ip netns exec mx-client curl --noproxy '*' -fsS --max-time 10 "http://$nextvip:18888/blob" > "$tmp/download"
cmp "$tmp/blob" "$tmp/download"
echo "Second service IP passed before and after retiring the original address"

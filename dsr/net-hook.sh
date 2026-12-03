#!/bin/sh
set -eu

IR=10.247.93.1
NL=10.247.93.2
inner=mxdsr-inner

case "$script_type:$dsr_role" in
up:iran)
    /usr/local/bin/masque-dsr-vip start iran "$service_port" "$service_vip"
    ;;
down:iran)
    /usr/local/bin/masque-dsr-vip stop
    ;;
up:netherlands)
    ip tunnel add "$inner" mode ipip local "$NL" remote "$IR" dev "$dev"
    trap 'ip tunnel del "$inner"' EXIT
    # Return traffic uses the public uplink. Only the tunnel needs loose RPF.
    # A numbered inner interface lets loose reverse-path validation use the public route.
    ip address add "$NL/32" scope host dev "$inner"
    echo 2 > "/proc/sys/net/ipv4/conf/$inner/rp_filter"
    ip link set "$inner" mtu 1500 up
    nft -f - <<EOF
create table inet mxdsr
add set inet mxdsr service_ips { type ipv4_addr; }
add chain inet mxdsr input { type filter hook input priority -10; policy accept; }
add rule inet mxdsr input iifname "$inner" ip daddr @service_ips tcp dport $service_port accept
add rule inet mxdsr input iifname "$inner" drop
add rule inet mxdsr input iifname "$dev" ip saddr $IR ip daddr $NL ip protocol 4 counter accept
add rule inet mxdsr input iifname "$dev" drop
add chain inet mxdsr forward { type filter hook forward priority -10; policy accept; }
add rule inet mxdsr forward iifname { "$dev", "$inner" } drop
EOF
    trap 'nft delete table inet mxdsr; ip tunnel del "$inner"' EXIT
    /usr/local/bin/masque-dsr-vip start netherlands "$service_port" "$service_vip"
    trap - EXIT
    ;;
down:netherlands)
    /usr/local/bin/masque-dsr-vip stop
    nft delete table inet mxdsr
    ip tunnel del "$inner"
    ;;
*) exit 1 ;;
esac

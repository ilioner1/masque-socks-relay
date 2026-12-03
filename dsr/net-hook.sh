#!/bin/sh
set -eu

IR=10.247.93.1
NL=10.247.93.2
service="$service_vip:$service_port"
inner=mxdsr-inner

case "$script_type:$dsr_role" in
up:iran)
    # Refuse to replace an existing IPVS service.
    ipvsadm -A -t "$service" -s rr
    if ! ipvsadm -a -t "$service" -r "$NL" -i; then
        ipvsadm -D -t "$service"
        exit 1
    fi
    ;;
down:iran)
    ipvsadm -D -t "$service"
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
add chain inet mxdsr input { type filter hook input priority -10; policy accept; }
add rule inet mxdsr input iifname "$inner" ip daddr $service_vip tcp dport $service_port accept
add rule inet mxdsr input iifname "$inner" drop
add rule inet mxdsr input iifname "$dev" ip saddr $IR ip daddr $NL ip protocol 4 counter accept
add rule inet mxdsr input iifname "$dev" drop
add chain inet mxdsr forward { type filter hook forward priority -10; policy accept; }
add rule inet mxdsr forward iifname { "$dev", "$inner" } drop
EOF
    trap - EXIT
    ;;
down:netherlands)
    nft delete table inet mxdsr
    ip tunnel del "$inner"
    ;;
*) exit 1 ;;
esac

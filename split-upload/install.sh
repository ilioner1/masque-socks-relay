#!/usr/bin/env bash
set -euo pipefail
umask 077
[[ $EUID == 0 ]] || { echo 'Run with sudo'; exit 1; }
role=${1:-}
cfg=/etc/split-upload
app=/opt/split-upload-v1
unit=split-relay.service
override=/etc/systemd/system/split-relay.service.d/80-masque-upload.conf
exec 9>/run/split-upload-install.lock
flock -n 9 || { echo 'Another split upload install is running'; exit 1; }
if [[ $role == rollback ]]; then
  [[ -f $override ]] || { echo 'No upload override installed'; exit 0; }
  rm -- "$override"
  systemctl daemon-reload
  systemctl restart "$unit"
  exit
fi
[[ $role == outside || $role == iran ]] || { echo 'Use outside, iran, or rollback'; exit 2; }
src=$(cd "$(dirname "$0")" && pwd)
install -d -m755 "$app"
install -d -m700 "$cfg"
if [[ $role == outside ]]; then
  read -rp 'Public IPv4 of this outside server: ' ip </dev/tty
  ip=$(python3 -c 'import ipaddress,sys; print(ipaddress.IPv4Address(sys.argv[1]))' "$ip")
  if ! timeout 3 bash -c 'exec 3<>/dev/tcp/127.0.0.1/8880'; then echo 'Configure the XHTTP inbound on 0.0.0.0:8880 first'; exit 1; fi
  if ! systemctl is-active --quiet split-upload-gateway && [[ -n $(ss -Hltn 'sport = :18443') ]]; then echo 'TCP 18443 in use'; exit 1; fi
  install -m644 "$src"/{gateway.py,aether_transport.py} "$app/"
  apt-get install -y python3-venv openssl
  (umask 022; python3 -m venv "$app/venv" && "$app/venv/bin/pip" install 'websockets==15.0.1')
  if [[ ! -s $cfg/token ]]; then openssl rand -hex 32 > "$cfg/token"; fi
  if [[ ! -s $cfg/cert.pem ]]; then
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 365 -subj "/CN=$ip" -addext "subjectAltName=IP:$ip" -out "$cfg/cert.pem" -keyout "$cfg/key.pem"
  fi
  openssl verify -trusted "$cfg/cert.pem" -partial_chain -verify_ip "$ip" "$cfg/cert.pem"
  cat >/etc/systemd/system/split-upload-gateway.service <<EOF
[Unit]
After=network-online.target
[Service]
DynamicUser=yes
LoadCredential=bond-token:$cfg/token
LoadCredential=cert:$cfg/cert.pem
LoadCredential=key:$cfg/key.pem
ExecStart=$app/venv/bin/python -u $app/gateway.py gateway --bind 0.0.0.0 --port 18443 --cert %d/cert --key %d/key --max-paths 500
Restart=on-failure
LimitNOFILE=16384
[Install]
WantedBy=multi-user.target
EOF
  systemctl daemon-reload
  systemctl enable --now split-upload-gateway
  for i in {1..20}; do [[ -n $(ss -Hltn 'sport = :18443') ]] && break; sleep .4; done
  systemctl is-active --quiet split-upload-gateway
  [[ -n $(ss -Hltn 'sport = :18443') ]]
  echo 'Pairing code for the Iran server (keep private):'
  python3 - "$ip" "$cfg" <<'PY'
import base64,json,sys
from pathlib import Path
p=Path(sys.argv[2])
print(base64.urlsafe_b64encode(json.dumps([sys.argv[1],(p/'token').read_text().strip(),(p/'cert.pem').read_text()]).encode()).decode())
PY
  exit
fi
[[ -f /etc/systemd/system/split-relay.service ]] || { echo 'Install the original Iran split-relay first'; exit 1; }
if [[ -f $override ]]; then systemctl status "$unit" --no-pager; exit; fi
install -m755 "$src"/{split-upload,aether} "$app/"
install -m644 "$src/peers.txt" "$app/"
read -rsp 'Paste outside pairing code: ' pair </dev/tty
echo
printf '%s' "$pair" | python3 -c '
import base64,ipaddress,json,re,sys
from pathlib import Path
ip,token,cert=json.loads(base64.b64decode(sys.stdin.read().strip(),altchars=b"-_",validate=True))
ip=str(ipaddress.IPv4Address(ip))
assert re.fullmatch("[a-f0-9]{64}",token) and cert.startswith("-----BEGIN CERTIFICATE-----")
p=Path(sys.argv[1])
(p/"ip").write_text(ip)
(p/"token").write_text(token)
(p/"cert.pem").write_text(cert)' "$cfg"
unset pair
ip=$(cat "$cfg/ip")
openssl verify -trusted "$cfg/cert.pem" -partial_chain -verify_ip "$ip" "$cfg/cert.pem"
mkdir -p "$(dirname "$override")"
cat >"$override" <<EOF
[Service]
StateDirectory=split-upload
StateDirectoryMode=0700
LoadCredential=bond-token:$cfg/token
LoadCredential=gateway-ca:$cfg/cert.pem
ExecStart=
ExecStart=$app/split-upload client --url wss://$ip:18443/bond --socks-port 8880 --listen-ip 0.0.0.0 --endpoints $app/peers.txt --aether-bin $app/aether --aether-state /var/lib/split-upload --ca-file %d/gateway-ca --max-paths 500 --probe-rate 50
TasksMax=infinity
LimitNOFILE=65536
EOF
recover() {
  rm -f -- "$override"
  systemctl daemon-reload
  systemctl restart "$unit"
  echo 'Previous direct upload service restored' >&2
}
trap recover ERR
trap 'recover; exit 130' INT TERM
systemctl daemon-reload
systemctl restart "$unit"
ok=0
for i in {1..60}; do
  invocation=$(systemctl show "$unit" -p InvocationID --value)
  if [[ -n $invocation ]] && journalctl --no-pager -o cat "_SYSTEMD_INVOCATION_ID=$invocation" | grep 'Path online .*transport=WARP/masque' >/dev/null; then ok=1; break; fi
  sleep 2
done
[[ $ok == 1 ]]
trap - ERR INT TERM
echo 'Authenticated MASQUE upload path ready'

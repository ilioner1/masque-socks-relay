#!/usr/bin/env python3
"""Manage service addresses for one running masque-dsr instance."""
import fcntl
import ipaddress
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def run(*args):
    subprocess.run(args, check=True)


def save(path, data):
    with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, delete=False) as f:
        json.dump(data, f)
        tmp = f.name
    os.replace(tmp, path)


def validate(value):
    addr = ipaddress.IPv4Address(value)
    interfaces = json.loads(subprocess.check_output(["ip", "-j", "-4", "addr", "show"]))
    if addr.is_multicast or addr.is_loopback or addr.is_unspecified or not any(
        item["local"] == str(addr) for iface in interfaces for item in iface["addr_info"]
    ):
        raise ValueError(f"{addr} must be a locally assigned service IPv4")
    return str(addr)


def change(role, port, address, add):
    endpoint = f"{address}:{port}"
    if role == "netherlands":
        run("nft", "add" if add else "delete", "element", "inet", "mxdsr",
            "service_ips", "{", address, "}")
    elif add:
        run("ipvsadm", "-A", "-t", endpoint, "-s", "rr")
        try:
            run("ipvsadm", "-a", "-t", endpoint, "-r", "10.247.93.2", "-i")
        except subprocess.CalledProcessError:
            run("ipvsadm", "-D", "-t", endpoint)
            raise
    else:
        run("ipvsadm", "-D", "-t", endpoint)


def main(args):
    os.environ["PATH"] = "/usr/sbin:/usr/bin:/sbin:/bin"
    if os.geteuid() != 0:
        raise ValueError("Run as root")
    action = args[0] if args else "list"
    expected = {"list": 1, "add": 2, "remove": 2, "start": 4, "stop": 1}
    if action not in expected or (args and len(args) != expected[action]):
        raise ValueError("Usage: masque-dsr-vip list | add IP | remove IP")
    state_dir = Path("/run/masque-dsr") / str(os.stat("/proc/self/ns/net").st_ino)
    state_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
    state = state_dir / "active.json"
    with (state_dir / "lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if action == "start":
            if state.exists():
                raise ValueError("An instance is already registered in this network namespace")
            _, role, port, primary = args
            if role not in ("iran", "netherlands") or not 1 <= int(port) <= 65535:
                raise ValueError("Invalid service parameters")
            primary = validate(primary)
            config = Path(f"/etc/masque-dsr/vips-{role}-{int(port)}.json")
            saved = json.loads(config.read_text()) if config.exists() else []
            addresses = list(dict.fromkeys([primary] + [validate(ip) for ip in saved]))
            applied = []
            try:
                for ip in addresses:
                    change(role, port, ip, True)
                    applied.append(ip)
                save(state, [role, port, addresses])
            except Exception:
                for ip in reversed(applied):
                    change(role, port, ip, False)
                raise
            return
        if not state.exists():
            if action == "stop":
                return
            raise ValueError("Start the updated masque-dsr instance on this host first")
        role, port, addresses = json.loads(state.read_text())
        config = Path(f"/etc/masque-dsr/vips-{role}-{port}.json")
        if action == "list":
            print(f"{role} TCP/{port}")
            print("\n".join(addresses))
            return
        if action == "stop":
            for ip in addresses.copy():
                change(role, port, ip, False)
                addresses.remove(ip)
                save(state, [role, port, addresses])
            state.unlink()
            return
        add = action == "add"
        ip = validate(args[1]) if add else str(ipaddress.IPv4Address(args[1]))
        if (ip in addresses) == add:
            return
        if not add and len(addresses) == 1:
            raise ValueError("Add and test a replacement before retiring the last address")
        updated = addresses + [ip] if add else [a for a in addresses if a != ip]
        change(role, port, ip, add)
        try:
            save(config, updated)
            save(state, [role, port, updated])
        except OSError:
            change(role, port, ip, not add)
            save(config, addresses)
            raise
        print(f"{role} TCP/{port}: {', '.join(updated)}")


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))

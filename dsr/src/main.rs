use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode};

fn ask(label: &str) -> Result<String, String> {
    print!("{label}: ");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let mut line = String::new();
    io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
    Ok(line.trim().to_owned())
}

fn start() -> Result<(), String> {
    let role = ask("Role (iran/netherlands)")?;
    if role != "iran" && role != "netherlands" {
        return Err("Unknown role".into());
    }
    let vip: Ipv4Addr = ask("Locally assigned Iran service IPv4")?
        .parse().map_err(|_| "Invalid service IPv4")?;
    let addresses = Command::new("ip").args(["-4", "-o", "addr", "show"])
        .output().map_err(|e| e.to_string())?;
    let local = addresses.status.success() && String::from_utf8_lossy(&addresses.stdout)
        .lines().filter_map(|line| line.split_whitespace().nth(3))
        .filter_map(|cidr| cidr.split('/').next()?.parse::<Ipv4Addr>().ok())
        .any(|ip| ip == vip);
    if !local || vip.is_loopback() || vip.is_unspecified() || vip.is_multicast() {
        return Err("Service IPv4 must already be assigned on this host".into());
    }
    let port: u16 = ask("Public Xray TCP inbound port")?.parse().map_err(|_| "Invalid port")?;
    if port == 0 { return Err("Port must be nonzero".into()); }
    let peer = ask("Other server certificate SHA256 fingerprint")?;
    if peer.split(':').count() != 32 || !peer.split(':').all(|s|
        s.len() == 2 && s.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err("Expected 32 colon-separated hex bytes".into());
    }

    let mut cmd = Command::new("openvpn");
    cmd.args(["--dev", "mxdsr0", "--dev-type", "tun", "--topology", "p2p",
        "--tun-mtu", "1540", "--disable-dco", "--cert", "/etc/masque-dsr/host.crt",
        "--key", "/etc/masque-dsr/host.key", "--peer-fingerprint", &peer,
        "--script-security", "2", "--up", "/etc/masque-dsr/vip-hook-v2.sh",
        "--down", "/etc/masque-dsr/vip-hook-v2.sh", "--down-pre",
        "--setenv", "dsr_role", &role, "--setenv", "service_vip", &vip.to_string(),
        "--setenv", "service_port", &port.to_string(),
        "--ping", "10", "--ping-restart", "60"]);
    if role == "iran" {
        let endpoint: SocketAddrV4 = ask("Netherlands transport IPv4:port")?
            .parse().map_err(|_| "Invalid transport endpoint")?;
        if endpoint.ip() == &vip || endpoint.port() == 0 { return Err("Use the separate transport address".into()); }
        let gateway_port = std::env::var("MASQUE_SOCKS_PORT").unwrap_or_else(|_| "4448".into());
        let gateway_port = gateway_port.parse::<std::num::NonZeroU16>()
            .map_err(|_| "MASQUE_SOCKS_PORT must be a port from 1 to 65535")?;
        eprintln!("Using existing MASQUE SOCKS5 gateway at 127.0.0.1:{gateway_port}");
        cmd.args(["--proto", "tcp-client", "--tls-client", "--remote",
            &endpoint.ip().to_string(), &endpoint.port().to_string(), "--nobind",
            "--socks-proxy", "127.0.0.1", &gateway_port.to_string(), "--ifconfig", "10.247.93.1", "10.247.93.2"]);
    } else {
        let endpoint: SocketAddrV4 = ask("Local Netherlands transport IPv4:port")?
            .parse().map_err(|_| "Invalid bind endpoint")?;
        if endpoint.port() == 0 || endpoint.ip().is_unspecified() || endpoint.ip() == &vip {
            return Err("Use a separate local transport address".into());
        }
        cmd.args(["--proto", "tcp-server", "--tls-server", "--dh", "none",
            "--local", &endpoint.ip().to_string(), "--lport", &endpoint.port().to_string(),
            "--ifconfig", "10.247.93.2", "10.247.93.1"]);
    }
    Err(cmd.exec().to_string())
}

fn main() -> ExitCode {
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => { eprintln!("{error}"); ExitCode::FAILURE }
    }
}

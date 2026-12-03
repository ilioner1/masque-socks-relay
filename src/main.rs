use std::env;
use std::fmt;
use std::io::{self, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const DEFAULT_LISTEN: &str = "127.0.0.1:1070";
const DEFAULT_UPSTREAM: &str = "127.0.0.1:4448";
const DEFAULT_CONNECT_TIMEOUT_MS: u64 = 5_000;
const DEFAULT_IDLE_TIMEOUT_SECS: u64 = 300;
const DEFAULT_MAX_CONNECTIONS: usize = 4_096;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Config {
    listen: SocketAddr,
    upstream: String,
    connect_timeout: Duration,
    idle_timeout: Duration,
    max_connections: usize,
}

#[derive(Debug, PartialEq, Eq)]
enum ParseResult {
    Run(Config),
    Help,
    Version,
}

#[derive(Debug, PartialEq, Eq)]
struct ConfigError(String);

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn parse_number<T>(flag: &str, value: &str) -> Result<T, ConfigError>
where
    T: std::str::FromStr,
{
    value
        .parse::<T>()
        .map_err(|_| ConfigError(format!("invalid value for {flag}: {value}")))
}

fn parse_args<I>(arguments: I) -> Result<ParseResult, ConfigError>
where
    I: IntoIterator<Item = String>,
{
    let mut listen = DEFAULT_LISTEN.to_owned();
    let mut upstream = DEFAULT_UPSTREAM.to_owned();
    let mut connect_timeout_ms = DEFAULT_CONNECT_TIMEOUT_MS;
    let mut idle_timeout_secs = DEFAULT_IDLE_TIMEOUT_SECS;
    let mut max_connections = DEFAULT_MAX_CONNECTIONS;
    let mut arguments = arguments.into_iter();

    while let Some(flag) = arguments.next() {
        match flag.as_str() {
            "-h" | "--help" => return Ok(ParseResult::Help),
            "-V" | "--version" => return Ok(ParseResult::Version),
            "--listen" => {
                listen = arguments
                    .next()
                    .ok_or_else(|| ConfigError("--listen requires HOST:PORT".to_owned()))?;
            }
            "--upstream" => {
                upstream = arguments
                    .next()
                    .ok_or_else(|| ConfigError("--upstream requires HOST:PORT".to_owned()))?;
            }
            "--connect-timeout-ms" => {
                let value = arguments.next().ok_or_else(|| {
                    ConfigError("--connect-timeout-ms requires an integer".to_owned())
                })?;
                connect_timeout_ms = parse_number("--connect-timeout-ms", &value)?;
            }
            "--idle-timeout-secs" => {
                let value = arguments.next().ok_or_else(|| {
                    ConfigError("--idle-timeout-secs requires an integer".to_owned())
                })?;
                idle_timeout_secs = parse_number("--idle-timeout-secs", &value)?;
            }
            "--max-connections" => {
                let value = arguments.next().ok_or_else(|| {
                    ConfigError("--max-connections requires an integer".to_owned())
                })?;
                max_connections = parse_number("--max-connections", &value)?;
            }
            _ => return Err(ConfigError(format!("unknown argument: {flag}"))),
        }
    }

    let listen = listen
        .parse::<SocketAddr>()
        .map_err(|_| ConfigError(format!("--listen must be a numeric HOST:PORT: {listen}")))?;
    validate_host_port("--upstream", &upstream)?;

    if connect_timeout_ms == 0 {
        return Err(ConfigError(
            "--connect-timeout-ms must be greater than zero".to_owned(),
        ));
    }
    if idle_timeout_secs == 0 {
        return Err(ConfigError(
            "--idle-timeout-secs must be greater than zero".to_owned(),
        ));
    }
    if max_connections == 0 {
        return Err(ConfigError(
            "--max-connections must be greater than zero".to_owned(),
        ));
    }

    Ok(ParseResult::Run(Config {
        listen,
        upstream,
        connect_timeout: Duration::from_millis(connect_timeout_ms),
        idle_timeout: Duration::from_secs(idle_timeout_secs),
        max_connections,
    }))
}

fn validate_host_port(flag: &str, value: &str) -> Result<(), ConfigError> {
    let (host, port) = value
        .rsplit_once(':')
        .ok_or_else(|| ConfigError(format!("{flag} requires HOST:PORT: {value}")))?;
    if host.is_empty() || host.chars().any(char::is_whitespace) {
        return Err(ConfigError(format!("invalid host for {flag}: {value}")));
    }
    let port = port
        .parse::<u16>()
        .map_err(|_| ConfigError(format!("invalid port for {flag}: {value}")))?;
    if port == 0 {
        return Err(ConfigError(format!("port for {flag} must not be zero")));
    }
    Ok(())
}

fn resolve_upstream(upstream: &str) -> io::Result<Vec<SocketAddr>> {
    let addresses: Vec<_> = upstream.to_socket_addrs()?.collect();
    if addresses.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            format!("upstream resolved to no addresses: {upstream}"),
        ));
    }
    Ok(addresses)
}

fn connect_upstream(config: &Config) -> io::Result<TcpStream> {
    let started = Instant::now();
    let mut last_error = None;

    for address in resolve_upstream(&config.upstream)? {
        let remaining = config
            .connect_timeout
            .checked_sub(started.elapsed())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "upstream connect timed out"))?;
        match TcpStream::connect_timeout(&address, remaining) {
            Ok(stream) => return Ok(stream),
            Err(error) => last_error = Some(error),
        }
    }

    Err(last_error
        .unwrap_or_else(|| io::Error::new(io::ErrorKind::AddrNotAvailable, "no upstream address")))
}

fn copy_direction(mut reader: TcpStream, mut writer: TcpStream) -> io::Result<u64> {
    match io::copy(&mut reader, &mut writer) {
        Ok(bytes) => {
            let _ = writer.shutdown(Shutdown::Write);
            Ok(bytes)
        }
        Err(error) => {
            let _ = reader.shutdown(Shutdown::Both);
            let _ = writer.shutdown(Shutdown::Both);
            Err(error)
        }
    }
}

#[allow(clippy::io_other_error)] // Rust 1.65 does not provide io::Error::other.
fn handle_connection(client: TcpStream, config: &Config) -> io::Result<()> {
    client.set_nodelay(true)?;
    client.set_read_timeout(Some(config.idle_timeout))?;
    client.set_write_timeout(Some(config.idle_timeout))?;

    let upstream = connect_upstream(config)?;
    upstream.set_nodelay(true)?;
    upstream.set_read_timeout(Some(config.idle_timeout))?;
    upstream.set_write_timeout(Some(config.idle_timeout))?;

    let client_upload = client.try_clone()?;
    let upstream_upload = upstream.try_clone()?;

    thread::scope(|scope| {
        let upload = scope.spawn(move || copy_direction(client_upload, upstream_upload));
        let download_result = copy_direction(upstream, client);
        let upload_result = upload
            .join()
            .map_err(|_| io::Error::new(io::ErrorKind::Other, "upload relay thread panicked"))?;

        match (upload_result, download_result) {
            (Err(error), _) | (_, Err(error)) => Err(error),
            (Ok(_), Ok(_)) => Ok(()),
        }
    })
}

struct ConnectionSlot {
    active: Arc<AtomicUsize>,
}

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        self.active.fetch_sub(1, Ordering::AcqRel);
    }
}

#[allow(deprecated)] // fetch_update keeps compatibility with the Rust 1.65 MSRV.
fn acquire_slot(active: &Arc<AtomicUsize>, maximum: usize) -> Option<ConnectionSlot> {
    active
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
            (current < maximum).then_some(current + 1)
        })
        .ok()
        .map(|_| ConnectionSlot {
            active: Arc::clone(active),
        })
}

fn run(config: Config) -> io::Result<()> {
    let listener = TcpListener::bind(config.listen)?;
    let active = Arc::new(AtomicUsize::new(0));
    eprintln!(
        "listening={} upstream={} max_connections={}",
        config.listen, config.upstream, config.max_connections
    );

    for incoming in listener.incoming() {
        let client = match incoming {
            Ok(client) => client,
            Err(error) => {
                eprintln!("accept_failed error={error}");
                continue;
            }
        };
        let peer = client.peer_addr().ok();
        let slot = match acquire_slot(&active, config.max_connections) {
            Some(slot) => slot,
            None => {
                eprintln!("connection_rejected peer={peer:?} reason=max_connections");
                let _ = client.shutdown(Shutdown::Both);
                continue;
            }
        };
        let config = config.clone();
        thread::spawn(move || {
            let _slot = slot;
            if let Err(error) = handle_connection(client, &config) {
                eprintln!("connection_failed peer={peer:?} error={error}");
            }
        });
    }
    Ok(())
}

fn print_help(mut output: impl Write) -> io::Result<()> {
    writeln!(
        output,
        "masque-socks-relay {}\n\
         Pass SOCKS5 TCP streams to an existing MASQUE/SOCKS5 gateway.\n\n\
         Usage:\n  masque-socks-relay [OPTIONS]\n\n\
         Options:\n\
           --listen HOST:PORT              Local listener [default: {DEFAULT_LISTEN}]\n\
           --upstream HOST:PORT            Existing SOCKS5 gateway [default: {DEFAULT_UPSTREAM}]\n\
           --connect-timeout-ms NUMBER     Upstream connect timeout [default: {DEFAULT_CONNECT_TIMEOUT_MS}]\n\
           --idle-timeout-secs NUMBER      Per-direction idle timeout [default: {DEFAULT_IDLE_TIMEOUT_SECS}]\n\
           --max-connections NUMBER        Concurrent connection limit [default: {DEFAULT_MAX_CONNECTIONS}]\n\
           -h, --help                      Show help\n\
           -V, --version                   Show version",
        env!("CARGO_PKG_VERSION")
    )
}

fn main() -> ExitCode {
    match parse_args(env::args().skip(1)) {
        Ok(ParseResult::Help) => {
            if let Err(error) = print_help(io::stdout()) {
                eprintln!("failed to write help: {error}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Ok(ParseResult::Version) => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(ParseResult::Run(config)) => match run(config) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("fatal: {error}");
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            eprintln!("configuration error: {error}\nUse --help for usage.");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Result<ParseResult, ConfigError> {
        parse_args(arguments.iter().map(|value| (*value).to_owned()))
    }

    #[test]
    fn defaults_match_the_gateway_contract() {
        let ParseResult::Run(config) = parse(&[]).unwrap() else {
            panic!("expected run configuration");
        };
        assert_eq!(config.listen, "127.0.0.1:1070".parse().unwrap());
        assert_eq!(config.upstream, "127.0.0.1:4448");
        assert_eq!(config.max_connections, 4_096);
    }

    #[test]
    fn accepts_explicit_configuration() {
        let ParseResult::Run(config) = parse(&[
            "--listen",
            "127.0.0.1:2070",
            "--upstream",
            "localhost:5555",
            "--connect-timeout-ms",
            "900",
            "--idle-timeout-secs",
            "45",
            "--max-connections",
            "64",
        ])
        .unwrap() else {
            panic!("expected run configuration");
        };
        assert_eq!(config.listen, "127.0.0.1:2070".parse().unwrap());
        assert_eq!(config.upstream, "localhost:5555");
        assert_eq!(config.connect_timeout, Duration::from_millis(900));
        assert_eq!(config.idle_timeout, Duration::from_secs(45));
        assert_eq!(config.max_connections, 64);
    }

    #[test]
    fn rejects_zero_limits_and_unknown_arguments() {
        assert!(parse(&["--max-connections", "0"]).is_err());
        assert!(parse(&["--connect-timeout-ms", "0"]).is_err());
        assert!(parse(&["--unknown"]).is_err());
    }

    #[test]
    fn connection_limit_is_atomic_and_released_by_drop() {
        let active = Arc::new(AtomicUsize::new(0));
        let first = acquire_slot(&active, 1).expect("first slot");
        assert!(acquire_slot(&active, 1).is_none());
        drop(first);
        assert!(acquire_slot(&active, 1).is_some());
    }
}

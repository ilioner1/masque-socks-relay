use std::io;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::thread;

fn relay(mut source: TcpStream, mut destination: TcpStream) -> io::Result<()> {
    match io::copy(&mut source, &mut destination) {
        Ok(_) => destination.shutdown(Shutdown::Write),
        Err(error) => {
            let _ = source.shutdown(Shutdown::Both);
            let _ = destination.shutdown(Shutdown::Both);
            Err(error)
        }
    }
}

fn handle(client: TcpStream, upstream: &str) -> io::Result<()> {
    let tunnel = TcpStream::connect(upstream)?;
    let client_reader = client.try_clone()?;
    let tunnel_writer = tunnel.try_clone()?;

    thread::scope(|scope| {
        let upload = scope.spawn(move || relay(client_reader, tunnel_writer));
        let download = relay(tunnel, client);
        upload.join().map_err(|_| io::Error::new(io::ErrorKind::Other, "upload thread panicked"))??;
        download
    })
}

fn main() -> io::Result<()> {
    let upstream = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "127.0.0.1:4448".to_owned());
    let listener = TcpListener::bind("127.0.0.1:10990")?;
    eprintln!("Listening on 127.0.0.1:10990, upstream {upstream}");

    for connection in listener.incoming() {
        let client = connection?;
        let upstream = upstream.clone();
        thread::spawn(move || {
            if let Err(error) = handle(client, &upstream) {
                eprintln!("Connection failed: {error}");
            }
        });
    }
    Ok(())
}

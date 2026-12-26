//! Exercise Unix signal handling in a child so the test runner never handles the signal.
#![cfg(unix)]

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn request(socket: TcpStream, data: &str, status: &str) -> BufReader<TcpStream> {
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut client = BufReader::new(socket);
    client.get_mut().write_all(data.as_bytes()).unwrap();
    let mut lines = client.by_ref().lines();
    assert!(lines.next().unwrap().unwrap().starts_with(status));
    while !lines.next().unwrap().unwrap().is_empty() {}
    client
}

#[test]
fn sigterm_drains_http_and_closes_upgraded_sockets() {
    let root = tempfile::tempdir().unwrap();
    let http = TcpListener::bind("127.0.0.1:0").unwrap();
    let media = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = http.local_addr().unwrap();
    let media_port = media.local_addr().unwrap().port();
    drop((http, media));
    let mut child = Server(
        Command::new(env!("CARGO_BIN_EXE_accordance-server"))
            .env("ACCORDANCE_DATA_PATH", root.path().join("data"))
            .env("ACCORDANCE_STORAGE_PATH", root.path().join("storage"))
            .env("ACCORDANCE_HOST", "127.0.0.1")
            .env("ACCORDANCE_PORT", address.port().to_string())
            .env("ACCORDANCE_WEBRTC_PORT", media_port.to_string())
            .env("ACCORDANCE_WEBRTC_ANNOUNCED_ADDRESS", "127.0.0.1")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let start = Instant::now();
    let socket = loop {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "server exited during startup"
        );
        if let Ok(socket) = TcpStream::connect(address) {
            break socket;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "server not ready"
        );
        sleep(Duration::from_millis(25));
    };

    let mut websocket = request(
        socket,
        "GET /?connectionParams=1 HTTP/1.1\r\nHost: localhost\r\nConnection: Upgrade\r\n\
         Upgrade: websocket\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
        "HTTP/1.1 101",
    );
    // Wait for the body reader to start before sending the signal.
    let mut http = request(
        TcpStream::connect(address).unwrap(),
        "POST /login HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\
         Expect: 100-continue\r\nContent-Length: 2\r\n\r\n",
        "HTTP/1.1 100",
    );
    assert!(
        Command::new("kill")
            .arg("-TERM")
            .arg(child.0.id().to_string())
            .status()
            .unwrap()
            .success()
    );
    let mut frame = [0; 4];
    websocket.read_exact(&mut frame).unwrap();
    assert_eq!(frame[0], 0x88);
    assert_eq!(u16::from_be_bytes([frame[2], frame[3]]), 1001);

    http.get_mut().write_all(b"{}").unwrap();
    let mut response = String::new();
    http.read_line(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 400"));
    let start = Instant::now();
    while child.0.try_wait().unwrap().is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "server did not drain"
        );
        sleep(Duration::from_millis(25));
    }
    assert!(child.0.wait().unwrap().success());
}

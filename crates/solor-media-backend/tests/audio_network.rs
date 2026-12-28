//! Cancellation of stalled HTTP audio transfers.
#![cfg(all(
    feature = "audio",
    feature = "network",
    not(target_family = "wasm"),
    not(target_os = "android")
))]

use anyhow::Result;
use solor_media_backend::SystemAudioBackend;
use solor_media_core::{AudioBackend, MediaOpenCancellation, Url};
use std::{
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::TcpListener,
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

#[test]
fn cancelling_audio_closes_the_connection_before_the_server_finishes() -> Result<()> {
    for partial_body in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = Url::parse(&format!("http://{}/slow.wav", listener.local_addr()?))?;
        let cancel = Arc::new(MediaOpenCancellation::default());
        let token = cancel.clone();
        let opening = thread::spawn(move || {
            SystemAudioBackend
                .open_cancellable(&url.into(), Box::new(|_| {}), token)
                .is_err()
        });
        let (accepted, connection) = mpsc::channel();
        thread::spawn(move || {
            let _ = accepted.send(listener.accept());
        });
        let (mut socket, _) = connection.recv_timeout(Duration::from_secs(3))??;
        socket.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut request = BufReader::new(&socket);
        let mut line = String::new();
        loop {
            line.clear();
            assert_ne!(request.read_line(&mut line)?, 0);
            if line == "\r\n" {
                break;
            }
        }
        if partial_body {
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 65536\r\n\r\nRIFF")?;
        }
        cancel.cancel();
        match socket.read(&mut [0]) {
            Ok(0) => (),
            Err(error) if error.kind() == ErrorKind::ConnectionReset => (),
            other => panic!("expected the client to disconnect, got {other:?}"),
        }
        assert!(opening.join().unwrap());
    }
    Ok(())
}

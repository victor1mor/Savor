use savor_testkit::{FakeClock, MockHttpResponse, MockHttpServer, TestTempDir};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, UNIX_EPOCH};

#[test]
fn test_temp_dir_creation_and_cleanup() -> Result<(), std::io::Error> {
    let path_copy;
    {
        let temp_dir = TestTempDir::new()?;
        path_copy = temp_dir.path().to_path_buf();
        assert!(path_copy.exists());
        assert!(path_copy.is_dir());
    }
    // Após a saída do escopo, o diretório deve ter sido removido
    assert!(!path_copy.exists());
    Ok(())
}

#[test]
fn test_fake_clock_progression() {
    let clock = FakeClock::epoch();
    assert_eq!(clock.now(), UNIX_EPOCH);

    let ten_secs = Duration::from_secs(10);
    clock.advance(ten_secs);
    assert_eq!(clock.now(), UNIX_EPOCH + ten_secs);

    let future = UNIX_EPOCH + Duration::from_secs(100);
    clock.set_now(future);
    assert_eq!(clock.now(), future);
}

#[test]
fn test_mock_http_server_response() -> Result<(), std::io::Error> {
    let custom_response = MockHttpResponse {
        status_code: 200,
        status_text: "OK".to_string(),
        headers: vec![("Content-Type".to_string(), "text/plain".to_string())],
        body: b"hello savor testkit".to_vec(),
    };

    let server = MockHttpServer::start_with_response(custom_response)?;
    let mut stream = TcpStream::connect(server.addr())?;

    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;

    let mut response_buf = Vec::new();
    stream.read_to_end(&mut response_buf)?;

    let response_str = String::from_utf8_lossy(&response_buf);
    assert!(response_str.contains("HTTP/1.1 200 OK"));
    assert!(response_str.contains("hello savor testkit"));

    Ok(())
}

#[test]
fn test_mock_http_rejects_incomplete_headers() -> std::io::Result<()> {
    let server = MockHttpServer::start()?;
    let mut stream = TcpStream::connect(server.addr())?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n")?;
    stream.shutdown(Shutdown::Write)?;

    // Sem a linha em branco final, o servidor deve fechar sem responder.
    assert_eq!(stream.read(&mut [0; 1])?, 0);
    Ok(())
}

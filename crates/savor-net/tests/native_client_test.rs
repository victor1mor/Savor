#![allow(clippy::unwrap_used)]
use futures_util::StreamExt;
use savor_net::http_client::{HttpClient, HttpRequest};
use savor_net::{NativeHttpClient, SsrfPolicy};
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::Duration,
};

fn request(url: &str) -> HttpRequest {
    HttpRequest::get(url)
}
fn client() -> NativeHttpClient {
    NativeHttpClient::new(
        SsrfPolicy::default().with_allow_private_ips(true),
        Duration::from_secs(3),
    )
}

#[tokio::test]
async fn streaming_delivers_bytes_before_origin_finishes() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut buffer = [0; 4096];
        assert!(socket.read(&mut buffer).unwrap() > 0);
        socket.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n3\r\nabc\r\n").unwrap();
        release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        socket.write_all(b"3\r\ndef\r\n0\r\n\r\n").unwrap();
    });
    let mut response = client().send_stream(request(&url)).await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(1), response.body.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(first, b"abc");
    release_tx.send(()).unwrap();
    let mut remaining = Vec::new();
    while let Some(chunk) = response.body.next().await {
        remaining.extend(chunk.unwrap());
    }
    assert_eq!(remaining, b"def");
    server.join().unwrap();
}

#[tokio::test]
async fn resolved_loopback_is_blocked_even_with_an_allowed_hostname() {
    let policy = SsrfPolicy::default().with_allowed_host("localhost");
    let client = NativeHttpClient::new(policy, Duration::from_secs(1));
    let error = client
        .send(request("http://localhost:12345/file"))
        .await
        .unwrap_err();
    assert_eq!(error.code.to_string(), "SSRF_BLOCKED");
}

#[tokio::test]
async fn redirect_is_validated_before_connecting_to_next_host() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut buffer = [0; 4096];
        assert!(socket.read(&mut buffer).unwrap() > 0);
        socket.write_all(b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.2:12345/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    });
    let client = NativeHttpClient::new(
        SsrfPolicy::default()
            .with_allow_private_ips(true)
            .with_blocked_host("127.0.0.2"),
        Duration::from_secs(1),
    );
    let error = client.send(request(&url)).await.unwrap_err();
    assert_eq!(error.code.to_string(), "SSRF_BLOCKED");
    server.join().unwrap();
}

fn read_request_head(socket: &mut std::net::TcpStream) -> String {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        let n = socket.read(&mut byte).unwrap();
        assert!(n > 0, "conexão fechada antes do fim do pedido");
        head.push(byte[0]);
    }
    String::from_utf8(head).unwrap()
}

#[tokio::test]
async fn bilibili_referer_never_reaches_an_unrelated_host() {
    let listener = TcpListener::bind(("localhost", 0)).unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let head = read_request_head(&mut socket);
        socket
            .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
            .unwrap();
        head.to_ascii_lowercase().contains("referer:")
    });
    client()
        .send(request(&url).with_header("Referer", "https://www.bilibili.com/"))
        .await
        .unwrap();
    assert!(!server.join().unwrap());
}

/// Dois pedidos seguidos ao mesmo host usam a MESMA conexão (pool com keep-alive).
/// O servidor só aceita uma conexão: se o cliente abrisse outra, o segundo pedido
/// ficaria sem resposta e o teste falharia por timeout.
#[tokio::test]
async fn sequential_requests_to_the_same_host_reuse_one_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let first = read_request_head(&mut socket);
        assert!(first.starts_with("GET /first "));
        socket
            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 7\r\n\r\nblocked")
            .unwrap();
        let second = read_request_head(&mut socket);
        assert!(second.starts_with("GET /second "));
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
    });
    let client = client();
    let first = client
        .send(request(&format!("{base}/first")))
        .await
        .unwrap();
    assert_eq!(first.status_code, 403);
    assert_eq!(first.body, b"blocked");
    let second = client
        .send(request(&format!("{base}/second")))
        .await
        .unwrap();
    assert_eq!(second.status_code, 200);
    assert_eq!(second.body, b"ok");
    server.join().unwrap();
}

#[tokio::test]
async fn truncated_error_body_preserves_status_but_never_becomes_media() {
    let client = client();
    for code in [403, 429, 503, 200, 206] {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            read_request_head(&mut socket);
            write!(socket, "HTTP/1.1 {code} Test\r\nContent-Length: 10\r\nRetry-After: 35\r\nConnection: close\r\n\r\nabc").unwrap();
        });
        let result = client.send(request(&url)).await;
        server.join().unwrap();
        if code < 400 {
            assert_eq!(result.unwrap_err().code.as_str(), "HTTP_TRANSPORT");
        } else {
            let response = result.unwrap();
            assert_eq!(response.status_code, code);
            assert_eq!(response.headers.get("retry-after"), Some("35"));
            assert_eq!(response.final_url, url);
            assert!(response.body.is_empty());
        }
    }
}

#[tokio::test]
async fn embedded_credentials_are_rejected_without_echoing_them() {
    let error = client()
        .send(request("http://username:private-secret@127.0.0.1/file"))
        .await
        .unwrap_err();
    assert!(!error.to_string().contains("private-secret"));
    assert_eq!(error.code.to_string(), "INVALID_URL");
}

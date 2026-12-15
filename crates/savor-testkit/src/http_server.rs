//! Servidor HTTP mock leve para testes de rede e download.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

fn read_request_head(stream: &mut TcpStream) -> std::io::Result<bool> {
    // No macOS o socket aceito pode herdar o modo não bloqueante do listener.
    stream.set_nonblocking(false)?;
    // O servidor atende um cliente por vez. Limite a espera de um cliente ocioso.
    stream.set_read_timeout(Some(std::time::Duration::from_millis(500)))?;
    let mut reader = BufReader::new(stream.take(8192));
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line)? != 0 {
        if line == b"\r\n" {
            return Ok(true);
        }
        line.clear();
    }
    Ok(false)
}

/// Resposta HTTP mock configurável.
#[derive(Debug, Clone)]
pub struct MockHttpResponse {
    /// Código HTTP (ex: 200, 404, 500).
    pub status_code: u16,
    /// Texto do status HTTP (ex: "OK", "Not Found").
    pub status_text: String,
    /// Headers HTTP customizados.
    pub headers: Vec<(String, String)>,
    /// Corpo da resposta HTTP.
    pub body: Vec<u8>,
}

impl Default for MockHttpResponse {
    fn default() -> Self {
        Self {
            status_code: 200,
            status_text: "OK".to_string(),
            headers: vec![("Content-Length".to_string(), "0".to_string())],
            body: Vec::new(),
        }
    }
}

/// Servidor HTTP básico em thread local para suporte a testes.
pub struct MockHttpServer {
    addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockHttpServer {
    /// Inicia o servidor HTTP mock com resposta padrão 200 OK vazia.
    pub fn start() -> Result<Self, std::io::Error> {
        Self::start_with_response(MockHttpResponse::default())
    }

    /// Inicia o servidor HTTP mock com uma resposta configurada.
    pub fn start_with_response(response: MockHttpResponse) -> Result<Self, std::io::Error> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_clone = Arc::clone(&shutdown);

        let handle = thread::spawn(move || {
            let _ = listener.set_nonblocking(true);
            while !shutdown_clone.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        if !matches!(read_request_head(&mut stream), Ok(true)) {
                            continue;
                        }

                        let mut resp_bytes = format!(
                            "HTTP/1.1 {} {}\r\n",
                            response.status_code, response.status_text
                        );
                        for (k, v) in &response.headers {
                            resp_bytes.push_str(&format!("{k}: {v}\r\n"));
                        }
                        resp_bytes.push_str("\r\n");

                        let _ = stream.write_all(resp_bytes.as_bytes());
                        let _ = stream.write_all(&response.body);
                        let _ = stream.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            addr,
            shutdown,
            handle: Some(handle),
        })
    }

    /// Retorna a URL base do servidor (ex: "http://127.0.0.1:54321").
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Retorna o endereço SocketAddr em que o servidor está escutando.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for MockHttpServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

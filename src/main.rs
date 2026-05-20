use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::net::TcpStream;

struct HTTPRequest {
    method: String,
    path: String,
    user_agent: Option<String>,
    accept_encoding: Option<String>,
    connection: Option<String>,
    body: String,
}
struct HTTPResponse {
    status: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
}
const PUBLIC_DIRECTORY: &str = ".";

impl HTTPResponse {
    fn new(status: &str) -> Self {
        Self {
            status: status.to_string(),
            headers: Vec::new(),
            body: None,
        }
    }
    fn with_header(mut self, key: &str, value: &str) -> Self {
        self.headers.push((key.to_string(), value.to_string()));
        self
    }
    fn with_body(mut self, body: &[u8]) -> Self {
        self.body = Some(body.to_vec());
        self
    }
    fn compress_if(mut self, supports_gzip: bool) -> Self {
        if supports_gzip {
            if let Some(body) = &self.body {
                let mut encoder =
                    flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                if encoder.write_all(body).is_ok() {
                    if let Ok(compressed) = encoder.finish() {
                        self.body = Some(compressed);
                        self.headers
                            .push(("Content-Encoding".to_string(), "gzip".to_string()));
                    }
                }
            }
        }
        self
    }
    fn to_bytes(mut self) -> Vec<u8> {
        let mut response = String::new();

        response.push_str(&format!("HTTP/1.1 {}\r\n", self.status));

        let body_bytes = self.body.unwrap_or_default();
        if !body_bytes.is_empty() {
            self.headers
                .push(("Content-Length".to_string(), body_bytes.len().to_string()));
        }
        for (key, value) in self.headers {
            response.push_str(&format!("{}: {}\r\n", key, value));
        }
        response.push_str("\r\n");
        let mut response_bytes = response.into_bytes();
        response_bytes.extend(body_bytes);

        response_bytes
    }
}
impl HTTPRequest {
    fn parse(data: &[u8]) -> Option<Self> {
        let request_str = str::from_utf8(data).ok()?;
        let (headers, body) = request_str.split_once("\r\n\r\n")?;
        let mut lines = headers.lines();
        let first_line = lines.next()?;
        let mut parts = first_line.split_whitespace();
        let method = parts.next()?.to_string();
        let path = parts.next()?.to_string();

        let mut user_agent = None;
        let mut accept_encoding = None;
        let mut connection = None;
        for line in lines {
            match line.to_lowercase() {
                line if line.starts_with("user-agent:") => {
                    if let Some((_, value)) = line.split_once(':') {
                        user_agent = Some(value.trim().to_string());
                    }
                }
                line if line.starts_with("accept-encoding:") => {
                    if let Some((_, value)) = line.split_once(':') {
                        accept_encoding = Some(value.trim().to_string());
                    }
                }
                line if line.starts_with("connection") => {
                    if let Some((_, value)) = line.split_once(':') {
                        connection = Some(value.trim().to_string());
                    }
                }
                _ => {}
            }
        }

        Some(HTTPRequest {
            method,
            path,
            user_agent,
            accept_encoding,
            connection,
            body: body.to_string(),
        })
    }
}
fn main() {
    println!("Logs from your program will appear here!");

    let listener = TcpListener::bind("127.0.0.1:4221").unwrap();

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                std::thread::spawn(move || {
                    if let Err(e) = handle_connection(stream) {
                        println!("Error: {}", e);
                    }
                });
            }
            Err(e) => {
                println!("error: {}", e);
            }
        }
    }
}
fn handle_connection(mut stream: TcpStream) -> Result<(), std::io::Error> {
    loop {
        let mut buffer = [0; 1024];
        let bytes_read = stream.read(&mut buffer)?;
        if bytes_read == 0 {
            break;
        }
        let (response, close) = match HTTPRequest::parse(&buffer[..bytes_read]) {
            Some(req) => {
                let supports_gzip = req
                    .accept_encoding
                    .as_deref()
                    .unwrap_or("")
                    .split(',')
                    .map(|s| s.trim())
                    .any(|s| s == "gzip");
                let close = req
                    .connection
                    .as_deref()
                    .unwrap_or("")
                    .eq_ignore_ascii_case("close");

                let mut resp = match req.method.as_str() {
                    "GET" => match req.path.as_str() {
                        "/" => HTTPResponse::new("200 OK"),
                        path if path.starts_with("/echo/") => {
                            let message = path.strip_prefix("/echo/").unwrap_or("");
                            HTTPResponse::new("200 OK")
                                .with_header("Content-Type", "text/plain")
                                .with_body(message.as_bytes())
                                .compress_if(supports_gzip)
                        }
                        file if file.starts_with("/files/") => {
                            let filename = file.strip_prefix("/files/").unwrap_or("");
                            let file_path = format!("{}/{}", PUBLIC_DIRECTORY, filename);

                            match fs::read(file_path) {
                                Ok(contents) => HTTPResponse::new("200 OK")
                                    .with_header("Content-Type", "application/octet-stream")
                                    .with_body(&contents),
                                Err(_) => HTTPResponse::new("404 Not Found"),
                            }
                        }
                        "/user-agent" => {
                            let ua_string = req.user_agent.as_deref().unwrap_or("Unknown");
                            HTTPResponse::new("200 OK")
                                .with_header("Content-Type", "text/plain")
                                .with_body(ua_string.as_bytes())
                                .compress_if(supports_gzip)
                        }
                        _ => HTTPResponse::new("404 Not Found"),
                    },
                    "POST" => match req.path.as_str() {
                        file if file.starts_with("/files/") => {
                            let filename = file.strip_prefix("/files/").unwrap_or("");
                            let file_path = format!("{}/{}", PUBLIC_DIRECTORY, filename);

                            match fs::write(&file_path, req.body) {
                                Ok(_) => HTTPResponse::new("201 Created"),
                                Err(e) => {
                                    eprintln!("Failed to write file {}: {}", file_path, e);
                                    HTTPResponse::new("500 Internal Server Error")
                                }
                            }
                        }
                        _ => HTTPResponse::new("404 Not Found"),
                    },
                    _ => HTTPResponse::new("405 Method Not Allowed"),
                };
                if close {
                    resp = resp.with_header("Connection", "close");
                }
                (resp.to_bytes(), close)
            }
            None => (
                HTTPResponse::new("400 Bad Request")
                    .with_header("Connection", "close")
                    .to_bytes(),
                true,
            ),
        };
        stream.write_all(&response)?;
        stream.flush()?;
        if close {
            break;
        }
    }
    Ok(())
}

mod models;
use crate::models::http::{HttpRequest, HttpResponse};
use crate::models::renders::render_response_html;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let host = "127.0.0.1";
    let port = 1236;
    let address = format!("{host}:{port}");

    println!("Server is running on http://{address}");

    let server = TcpListener::bind(address)?;

    for stream in server.incoming() {
        let mut stream = stream?;
        println!("New connection: {}", stream.peer_addr()?);

        let data = read_http_message(&mut stream)?;
        let request = HttpRequest::from_bytes(data);

        let body = if request.body.is_empty() {
            b"OK".to_vec()
        } else {
            vec![b"Rusticorn Response: \n".to_vec(), request.body.clone()].concat()
        };

        let response = HttpResponse {
            status_code: 200,
            headers: vec![
                "Content-Type: text/html; charset=utf-8".as_bytes().to_vec(),
                "Content-Length: 0".as_bytes().to_vec(),
                "Server: Rusticorn/1.0.0".as_bytes().to_vec(),
                "Date: ".as_bytes().to_vec(),
                "Connection: close".as_bytes().to_vec(),
            ],
            body,
        };

        let response = render_response_html(&request, response);
        stream.write_all(response.as_bytes())?;
        stream.flush()?;
    }
    Ok(())
}

/// Read headers (until `\r\n\r\n` or `\n\n`), then any body indicated by Content-Length.
fn read_http_message(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];

    let header_end = read_headers(stream, &mut buf, &mut chunk)?;

    let content_length =
        content_length_from_headers(&buf[..header_end.min(buf.len())]).unwrap_or(0);
    let mut body_have = buf.len().saturating_sub(header_end);

    while body_have < content_length {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        body_have += n;
    }

    Ok(buf)
}

fn read_headers(
    stream: &mut TcpStream,
    buf: &mut Vec<u8>,
    chunk: &mut [u8; 1024],
) -> std::io::Result<usize> {
    loop {
        let n = stream.read(chunk)?;
        if n == 0 {
            break Ok(buf.len());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(end) = find_header_end(buf) {
            break Ok(end);
        }
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| i + 4)
        .or_else(|| buf.windows(2).position(|w| w == b"\n\n").map(|i| i + 2))
}

fn content_length_from_headers(headers: &[u8]) -> Option<usize> {
    let text = String::from_utf8_lossy(headers);
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                return value.trim().parse().ok();
            }
        }
    }
    None
}

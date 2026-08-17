#[derive(Debug)]
pub struct HttpRequest {
    pub method: String,
    pub path: Vec<u8>,
    pub version: String,
    pub headers: Vec<Vec<u8>>,
    pub body: Vec<u8>,
}

#[derive(Debug)]
pub struct HttpResponse {
    pub status_code: u16,
    pub headers: Vec<Vec<u8>>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub fn from_bytes(request: Vec<u8>) -> Self {
        let mut lines = request.split(|&b| b == b'\n');
        let request_line = strip_cr(lines.next().unwrap_or_default());
        let mut split_request_line = request_line.split(|&b| b == b' ');
        let method = split_request_line.next().unwrap_or_default().to_vec();
        let path = split_request_line.next().unwrap_or_default().to_vec();
        let version = split_request_line.next().unwrap_or_default().to_vec();
        let mut headers: Vec<Vec<u8>> = Vec::new();

        for line in lines.by_ref() {
            let header = strip_cr(line).to_vec();
            if header.is_empty() {
                break;
            }
            headers.push(header);
        }

        let body = lines
            .map(|line| strip_cr(line).to_vec())
            .collect::<Vec<_>>()
            .join(&b'\n');

        let method = String::from_utf8_lossy(&method).into_owned();
        let version = String::from_utf8_lossy(&version).into_owned();

        HttpRequest {
            method,
            path,
            version,
            headers,
            body,
        }
    }

    pub fn content_length(&self) -> Option<usize> {
        self.headers.iter().find_map(|header| {
            let line = String::from_utf8_lossy(header);
            let (name, value) = line.split_once(':')?;
            if name.eq_ignore_ascii_case("content-length") {
                value.trim().parse().ok()
            } else {
                None
            }
        })
    }
}

impl HttpResponse {
    pub fn status_text(&self) -> &'static str {
        match self.status_code {
            200 => "OK",
            201 => "Created",
            204 => "No Content",
            301 => "Moved Permanently",
            302 => "Found",
            304 => "Not Modified",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            500 => "Internal Server Error",
            501 => "Not Implemented",
            _ => "Unknown",
        }
    }

    pub fn header_pairs(&self) -> Vec<(String, String)> {
        self.headers
            .iter()
            .map(|header| {
                let line = String::from_utf8_lossy(header);
                let line = line.trim_end_matches('\r');
                match line.split_once(':') {
                    Some((name, value)) => (name.trim().to_string(), value.trim().to_string()),
                    None => (line.to_string(), String::new()),
                }
            })
            .collect()
    }

    pub fn header_value(&self, name: &str) -> Option<String> {
        self.header_pairs()
            .into_iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value)
    }

    pub fn set_header(&mut self, name: &str, value: &str) {
        let line = format!("{name}: {value}").into_bytes();
        let existing = self.headers.iter_mut().find(|header| {
            let header = String::from_utf8_lossy(header);
            match header.split_once(':') {
                Some((key, _)) => key.trim().eq_ignore_ascii_case(name),
                None => false,
            }
        });

        match existing {
            Some(header) => *header = line,
            None => self.headers.push(line),
        }
    }
}

fn strip_cr(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

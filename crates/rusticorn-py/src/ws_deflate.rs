//! RFC 7692 permessage-deflate helpers.

const TRAILER: [u8; 4] = [0x00, 0x00, 0xff, 0xff];

/// Negotiated extension value for the 101 response, if any.
pub fn negotiate_response(client_offer: &str, enabled: bool) -> Option<String> {
    if !enabled || !client_offer.contains("permessage-deflate") {
        return None;
    }
    let mut parts = vec!["permessage-deflate".to_string()];
    for segment in client_offer.split(';').map(str::trim) {
        if segment.starts_with("client_max_window_bits=") {
            parts.push(segment.to_string());
        }
        if segment == "client_no_context_takeover" {
            parts.push(segment.to_string());
        }
    }
    parts.push("server_no_context_takeover".to_string());
    Some(parts.join("; "))
}

pub fn decompress(input: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut buf = input.to_vec();
    buf.extend_from_slice(&TRAILER);
    miniz_oxide::inflate::decompress_to_vec_with_limit(&buf, input.len().saturating_mul(4) + 1024)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{e:?}")))
}

pub fn compress(input: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut output = miniz_oxide::deflate::compress_to_vec(input, 6);
    if output.ends_with(&TRAILER) {
        output.truncate(output.len() - TRAILER.len());
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_payload() {
        let data = b"hello websocket deflate test payload";
        let compressed = compress(data).unwrap();
        let restored = decompress(&compressed).unwrap();
        assert_eq!(restored, data);
    }
}

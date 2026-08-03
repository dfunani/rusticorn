use crate::config::StaticMap;
use http::{header, HeaderMap, HeaderValue, StatusCode};
use mime_guess::from_path;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone)]
pub struct StaticFileMeta {
    pub path: PathBuf,
    pub len: u64,
    pub mime: String,
    pub etag: String,
    pub last_modified: Option<http::HeaderValue>,
    pub cache_control: Option<http::HeaderValue>,
}

#[derive(Debug, Clone, Copy)]
pub struct ByteRange {
    pub start: u64,
    pub end: u64,
}

pub fn match_static_map<'a>(path: &str, maps: &'a [StaticMap]) -> Option<&'a StaticMap> {
    maps.iter().find(|m| {
        let prefix = m.url_prefix.trim_end_matches('/');
        path == prefix || path.starts_with(&format!("{prefix}/"))
    })
}

pub fn resolve_static_path(url_path: &str, map: &StaticMap) -> Option<PathBuf> {
    let prefix = map.url_prefix.trim_end_matches('/');
    let suffix = url_path.strip_prefix(prefix).unwrap_or(url_path);
    let suffix = suffix.trim_start_matches('/');
    if suffix.is_empty() {
        return None;
    }
    let mut resolved = map.directory.clone();
    for component in Path::new(suffix).components() {
        match component {
            Component::Normal(part) => resolved.push(part),
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
            Component::CurDir => {}
        }
    }
    Some(resolved)
}

pub async fn load_static_meta(
    file_path: &Path,
    expires_secs: Option<u64>,
) -> Result<Option<StaticFileMeta>, std::io::Error> {
    let meta = tokio::fs::metadata(file_path).await?;
    if !meta.is_file() {
        return Ok(None);
    }

    let len = meta.len();
    let modified = meta.modified().ok();
    let etag = format_etag(len, modified);

    let mime = from_path(file_path)
        .first_or_octet_stream()
        .to_string();

    let last_modified = modified.and_then(|m| {
        HeaderValue::from_str(&httpdate::fmt_http_date(m)).ok()
    });

    let cache_control = expires_secs.and_then(|secs| {
        HeaderValue::from_str(&format!("public, max-age={secs}"))
            .ok()
    });

    Ok(Some(StaticFileMeta {
        path: file_path.to_path_buf(),
        len,
        mime,
        etag,
        last_modified,
        cache_control,
    }))
}

pub fn format_etag(len: u64, modified: Option<SystemTime>) -> String {
    let mtime = modified
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("\"{mtime:x}-{len:x}\"")
}

pub fn is_not_modified(req_headers: &HeaderMap, etag: &str, last_modified: Option<&HeaderValue>) -> bool {
    if let Some(if_none) = req_headers.get(header::IF_NONE_MATCH) {
        if let Ok(val) = if_none.to_str() {
            for part in val.split(',') {
                let part = part.trim();
                if part == "*" || part == etag {
                    return true;
                }
            }
        }
    }
    if let (Some(if_mod), Some(lm)) = (req_headers.get(header::IF_MODIFIED_SINCE), last_modified)
    {
        if let (Ok(since), Ok(lm_str)) = (if_mod.to_str(), lm.to_str()) {
            if since == lm_str {
                return true;
            }
        }
    }
    false
}

pub fn parse_range_header(range: &str, file_len: u64) -> Option<ByteRange> {
    let range = range.strip_prefix("bytes=")?;
    if range.contains(',') {
        return None;
    }
    if let Some(suffix) = range.strip_prefix('-') {
        let n: u64 = suffix.parse().ok()?;
        if n == 0 || n > file_len {
            return None;
        }
        return Some(ByteRange {
            start: file_len.saturating_sub(n),
            end: file_len - 1,
        });
    }
    let (start_s, end_s) = range.split_once('-')?;
    let start: u64 = start_s.parse().ok()?;
    let end = if end_s.is_empty() {
        file_len - 1
    } else {
        end_s.parse().ok()?
    };
    if start > end || end >= file_len {
        return None;
    }
    Some(ByteRange { start, end })
}

pub fn static_response_headers(
    meta: &StaticFileMeta,
    range: Option<ByteRange>,
) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&meta.mime).unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(
        header::ETAG,
        HeaderValue::from_str(&meta.etag).unwrap_or_else(|_| HeaderValue::from_static("\"0\"")),
    );
    if let Some(ref lm) = meta.last_modified {
        headers.insert(header::LAST_MODIFIED, lm.clone());
    }
    if let Some(ref cc) = meta.cache_control {
        headers.insert(header::CACHE_CONTROL, cc.clone());
    }
    if let Some(r) = range {
        let len = r.end - r.start + 1;
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
        headers.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {}-{}/{}", r.start, r.end, meta.len))
                .unwrap(),
        );
    } else {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(meta.len));
    }
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers
}

pub fn static_status(range: Option<ByteRange>) -> StatusCode {
    if range.is_some() {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    }
}

pub fn not_modified_headers(meta: &StaticFileMeta) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::ETAG,
        HeaderValue::from_str(&meta.etag).unwrap_or_else(|_| HeaderValue::from_static("\"0\"")),
    );
    if let Some(ref lm) = meta.last_modified {
        headers.insert(header::LAST_MODIFIED, lm.clone());
    }
    if let Some(ref cc) = meta.cache_control {
        headers.insert(header::CACHE_CONTROL, cc.clone());
    }
    headers
}

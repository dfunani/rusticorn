use crate::models::http::{HttpRequest, HttpResponse};
use chrono::Utc;

pub fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn render_body_block(title: &str, body: &str) -> String {
    let content = if body.is_empty() {
        r#"<em class="empty">(empty)</em>"#.to_string()
    } else {
        format!("<pre>{}</pre>", escape_html(body))
    };

    format!(
        r#"<div class="body-block">
  <h3>{title}</h3>
  {content}
</div>"#
    )
}

pub fn render_headers_section(title: &str, headers: &[(String, String)]) -> String {
    let rows: String = headers
        .iter()
        .map(|(name, value)| {
            format!(
                r#"<div class="header-row">
  <span class="header-name">{}</span>
  <span class="header-value">{}</span>
</div>"#,
                escape_html(name),
                escape_html(value)
            )
        })
        .collect();

    let body = if headers.is_empty() {
        r#"<p class="empty">No headers</p>"#.to_string()
    } else {
        format!(r#"<div class="header-list">{rows}</div>"#)
    };

    format!(
        r#"<div class="headers-block">
  <h3>{title}</h3>
  {body}
</div>"#
    )
}

pub fn render_html_response(
    request: &HttpRequest,
    response: &HttpResponse,
    status_version: &str,
) -> String {
    let method = escape_html(&request.method);
    let path = escape_html(&String::from_utf8_lossy(&request.path));
    let version = escape_html(&request.version);
    let status_version = escape_html(status_version);
    let status_code = response.status_code;
    let status_text = escape_html(response.status_text());

    let request_body = String::from_utf8_lossy(&request.body);
    let response_body = String::from_utf8_lossy(&response.body);

    let request_headers: Vec<(String, String)> = request
        .headers
        .iter()
        .map(|h| {
            let line = String::from_utf8_lossy(h);
            let line = line.trim_end_matches('\r');
            match line.split_once(':') {
                Some((n, v)) => (n.trim().to_string(), v.trim().to_string()),
                None => (line.to_string(), String::new()),
            }
        })
        .collect();

    let request_headers_section = render_headers_section("Request headers", &request_headers);
    let request_body_section = render_body_block("Request body", &request_body);
    let response_headers_section =
        render_headers_section("Response headers", &response.header_pairs());
    let response_body_section = render_body_block("Response body", &response_body);

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{method} {path}</title>
  <style>
    :root {{
      --bg: #0f1419;
      --panel: #1a2332;
      --border: #2d3a4f;
      --text: #e7ecf3;
      --muted: #8b9bb4;
      --accent: #3d9cfd;
      --method: #3ecf8e;
      --status: #f0b429;
      --code: #0b1020;
      --chip: #243044;
    }}
    * {{ box-sizing: border-box; }}
    body {{
      margin: 0;
      min-height: 100vh;
      font-family: "SF Mono", "Menlo", "Consolas", ui-monospace, monospace;
      background:
        radial-gradient(ellipse at top left, #1a2a44 0%, transparent 50%),
        var(--bg);
      color: var(--text);
      line-height: 1.5;
      padding: 2rem;
    }}
    main {{
      max-width: 52rem;
      margin: 0 auto;
      display: flex;
      flex-direction: column;
      gap: 1.25rem;
    }}
    .panel {{
      background: var(--panel);
      border: 1px solid var(--border);
      border-radius: 12px;
      padding: 1.25rem;
    }}
    .panel > h2 {{
      margin: 0 0 1rem;
      font-size: 0.75rem;
      font-weight: 600;
      letter-spacing: 0.1em;
      text-transform: uppercase;
      color: var(--muted);
    }}
    .message-line {{
      display: flex;
      flex-wrap: wrap;
      gap: 0.75rem;
      align-items: baseline;
      background: var(--code);
      border: 1px solid var(--border);
      border-radius: 10px;
      padding: 1rem 1.25rem;
      margin-bottom: 1rem;
      font-size: 1.1rem;
    }}
    .method, .status-code {{
      font-weight: 700;
    }}
    .method {{ color: var(--method); }}
    .status-code {{ color: var(--status); }}
    .path, .status-text {{ color: var(--accent); }}
    .version {{ color: var(--muted); font-size: 0.9rem; }}
    .headers-block,
    .body-block {{
      margin-top: 1rem;
    }}
    .headers-block h3,
    .body-block h3 {{
      margin: 0 0 0.75rem;
      font-size: 0.7rem;
      letter-spacing: 0.1em;
      text-transform: uppercase;
      color: var(--muted);
    }}
    .header-list {{
      display: flex;
      flex-direction: column;
      gap: 0.55rem;
    }}
    .header-row {{
      display: grid;
      grid-template-columns: minmax(8rem, 12rem) 1fr;
      gap: 0.75rem 1rem;
      align-items: start;
      padding: 0.55rem 0.75rem;
      background: var(--code);
      border: 1px solid var(--border);
      border-radius: 8px;
    }}
    .header-name {{
      display: inline-block;
      padding: 0.15rem 0.5rem;
      border-radius: 999px;
      background: var(--chip);
      color: var(--accent);
      font-size: 0.8rem;
      font-weight: 600;
      width: fit-content;
      word-break: break-word;
    }}
    .header-value {{
      color: var(--text);
      word-break: break-word;
      padding-top: 0.15rem;
    }}
    pre {{
      margin: 0;
      padding: 1rem;
      background: var(--code);
      border: 1px solid var(--border);
      border-radius: 8px;
      overflow-x: auto;
      white-space: pre-wrap;
      word-break: break-word;
      font-size: 0.9rem;
    }}
    .empty {{
      color: var(--muted);
      font-style: italic;
      margin: 0;
    }}
    @media (max-width: 640px) {{
      .header-row {{
        grid-template-columns: 1fr;
      }}
    }}
  </style>
</head>
<body>
  <main>
    <section class="panel">
      <h2>Request</h2>
      <div class="message-line">
        <span class="method">{method}</span>
        <span class="path">{path}</span>
        <span class="version">{version}</span>
      </div>
      {request_headers_section}
      {request_body_section}
    </section>

    <section class="panel">
      <h2>Response</h2>
      <div class="message-line">
        <span class="version">{status_version}</span>
        <span class="status-code">{status_code}</span>
        <span class="status-text">{status_text}</span>
      </div>
      {response_headers_section}
      {response_body_section}
    </section>
  </main>
</body>
</html>"#
    )
}

pub fn render_response_html(request: &HttpRequest, mut response: HttpResponse) -> String {
    let status_version = "HTTP/1.1";
    let status_code = response.status_code;
    let status_text = response.status_text();

    response.set_header("Date", &Utc::now().to_rfc3339());

    // The rendered page displays Content-Length, so its digit count can change the page
    // size. Re-render until the advertised length matches the bytes actually sent.
    let mut html = render_html_response(request, &response, status_version);
    for _ in 0..4 {
        let length = html.len().to_string();
        if response.header_value("Content-Length").as_deref() == Some(length.as_str()) {
            break;
        }
        response.set_header("Content-Length", &length);
        html = render_html_response(request, &response, status_version);
    }
    response.set_header("Content-Length", &html.len().to_string());

    let header_block: String = response
        .header_pairs()
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();

    format!("{status_version} {status_code} {status_text}\r\n{header_block}\r\n{html}")
}

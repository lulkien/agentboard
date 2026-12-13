//! Thin stdio-to-daemon HTTP/1.1 forwarder for `agentboard mcp-stdio`.

use std::io::{BufRead, Read, Write};
use std::net::TcpStream;
use std::process::ExitCode;
use std::time::Duration;

const DEFAULT_URL: &str = "http://127.0.0.1:8765/mcp";
const IO_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Endpoint {
    host: String,
    port: u16,
    path: String,
}

impl Endpoint {
    fn host_header(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

pub fn run(actor: Option<String>) -> ExitCode {
    let Some(actor) = actor
        .or_else(|| std::env::var("AGENTBOARD_ACTOR").ok())
        .filter(|value| !value.trim().is_empty())
    else {
        eprintln!("agentboard mcp-stdio: set AGENTBOARD_ACTOR");
        return ExitCode::from(2);
    };

    let url = std::env::var("AGENTBOARD_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_URL.to_string());
    let endpoint = parse_http_url(&url);

    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();

    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let request_id = extract_id(line);
        let Ok(ref endpoint) = endpoint else {
            if let Err(ref err) = endpoint {
                fail(&mut stdout, request_id, err);
            }
            continue;
        };

        match post_json(endpoint, &actor, line) {
            Ok((status, body)) if (200..300).contains(&status) => {
                let trimmed = body.trim();
                if !trimmed.is_empty() {
                    let single_line = trimmed.lines().collect::<Vec<_>>().join(" ");
                    let _ = writeln!(stdout, "{single_line}");
                    let _ = stdout.flush();
                }
            }
            Ok((status, body)) => {
                fail(
                    &mut stdout,
                    request_id,
                    &format!("HTTP {status}: {}", body.trim()),
                );
            }
            Err(err) => {
                fail(
                    &mut stdout,
                    request_id,
                    &format!("cannot reach {url}: {err}"),
                );
            }
        }
    }

    ExitCode::SUCCESS
}

fn fail(stdout: &mut impl Write, request_id: Option<serde_json::Value>, text: &str) {
    let Some(id) = request_id else {
        return;
    };
    let reply = serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": -32603,
            "message": format!("agentboard mcp-stdio: {text}"),
        }
    });
    let _ = writeln!(stdout, "{reply}");
    let _ = stdout.flush();
}

fn extract_id(line: &str) -> Option<serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(line)
        .ok()?
        .get("id")
        .filter(|value| !value.is_null())
        .cloned()
}

fn parse_http_url(url: &str) -> Result<Endpoint, String> {
    let Some(rest) = url.strip_prefix("http://") else {
        if let Some((scheme, _)) = url.split_once("://") {
            return Err(format!(
                "unsupported URL scheme {scheme:?} in {url:?}: only http:// is supported"
            ));
        }
        return Err(format!(
            "invalid URL {url:?}: expected http://host[:port][/path]"
        ));
    };

    let (authority, path) = match rest.split_once('/') {
        Some((auth, tail)) => (auth, format!("/{tail}")),
        None => (rest, "/".to_string()),
    };

    if authority.is_empty() {
        return Err(format!("invalid URL {url:?}: missing host"));
    }

    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((ipv6, tail)) = after_open.split_once(']') else {
            return Err(format!("invalid URL {url:?}: unclosed IPv6 host"));
        };
        if ipv6.is_empty() {
            return Err(format!("invalid URL {url:?}: empty IPv6 host"));
        }
        let port = if tail.is_empty() {
            80
        } else if let Some(port_str) = tail.strip_prefix(':') {
            port_str
                .parse::<u16>()
                .map_err(|_| format!("invalid port in {url:?}"))?
        } else {
            return Err(format!("invalid authority in {url:?}"));
        };
        (ipv6.to_string(), port)
    } else if let Some((host, port_str)) = authority.split_once(':') {
        if host.is_empty() {
            return Err(format!("invalid URL {url:?}: missing host"));
        }
        let port = port_str
            .parse::<u16>()
            .map_err(|_| format!("invalid port in {url:?}"))?;
        (host.to_string(), port)
    } else {
        (authority.to_string(), 80)
    };

    Ok(Endpoint { host, port, path })
}

fn post_json(endpoint: &Endpoint, actor: &str, body: &str) -> Result<(u16, String), String> {
    let mut stream = TcpStream::connect((endpoint.host.as_str(), endpoint.port))
        .map_err(|err| err.to_string())?;
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    let request = format!(
        "POST {} HTTP/1.1\r\n\
         Host: {}\r\n\
         Content-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\n\
         Authorization: Bearer {}\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\
         \r\n\
         {}",
        endpoint.path,
        endpoint.host_header(),
        actor,
        body.len(),
        body
    );

    stream
        .write_all(request.as_bytes())
        .map_err(|err| err.to_string())?;
    stream.flush().map_err(|err| err.to_string())?;

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|err| err.to_string())?;

    let Some(header_end) = raw.windows(4).position(|window| window == b"\r\n\r\n") else {
        return Err("malformed HTTP response: missing header terminator".to_string());
    };
    let head = String::from_utf8_lossy(&raw[..header_end]);
    let body_bytes = &raw[header_end + 4..];

    let mut lines = head.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| "malformed HTTP response: missing status line".to_string())?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| format!("malformed HTTP status line: {status_line}"))?;

    let mut chunked = false;
    let mut content_length: Option<usize> = None;
    for header in lines {
        if let Some((name, value)) = header.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim();
            if name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            } else if name == "content-length" {
                content_length = value.parse::<usize>().ok();
            }
        }
    }

    let decoded = if chunked {
        decode_chunked(body_bytes)?
    } else if let Some(len) = content_length {
        let slice = &body_bytes[..body_bytes.len().min(len)];
        String::from_utf8_lossy(slice).into_owned()
    } else {
        String::from_utf8_lossy(body_bytes).into_owned()
    };

    Ok((status, decoded))
}

fn decode_chunked(bytes: &[u8]) -> Result<String, String> {
    let mut out = Vec::new();
    let mut rest = bytes;
    loop {
        let Some(crlf) = rest.windows(2).position(|window| window == b"\r\n") else {
            return Err("malformed chunked response: missing chunk size".to_string());
        };
        let size_line = std::str::from_utf8(&rest[..crlf])
            .map_err(|_| "malformed chunked response: non-UTF8 size".to_string())?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| format!("malformed chunked response: invalid size {size_hex:?}"))?;
        rest = &rest[crlf + 2..];
        if size == 0 {
            break;
        }
        if rest.len() < size + 2 {
            return Err("malformed chunked response: truncated chunk".to_string());
        }
        out.extend_from_slice(&rest[..size]);
        rest = &rest[size + 2..];
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_http_url_accepts_ipv4_ipv6_and_default_port() {
        assert_eq!(
            parse_http_url("http://127.0.0.1:8765/mcp").unwrap(),
            Endpoint {
                host: "127.0.0.1".to_string(),
                port: 8765,
                path: "/mcp".to_string(),
            }
        );
        assert_eq!(
            parse_http_url("http://localhost").unwrap(),
            Endpoint {
                host: "localhost".to_string(),
                port: 80,
                path: "/".to_string(),
            }
        );
        assert_eq!(
            parse_http_url("http://[::1]:9000/mcp/coder").unwrap(),
            Endpoint {
                host: "::1".to_string(),
                port: 9000,
                path: "/mcp/coder".to_string(),
            }
        );
    }

    #[test]
    fn parse_http_url_rejects_https_and_invalid_urls() {
        let https = parse_http_url("https://127.0.0.1:8765/mcp").unwrap_err();
        assert!(https.contains("unsupported URL scheme"), "{https}");
        assert!(parse_http_url("127.0.0.1:8765/mcp").is_err());
        assert!(parse_http_url("http:///mcp").is_err());
        assert!(parse_http_url("http://127.0.0.1:notaport/mcp").is_err());
    }

    #[test]
    fn decode_chunked_reassembles_chunks() {
        let raw = b"4\r\n{\"id\r\n5\r\n\":1}\n\r\n0\r\n\r\n";
        assert_eq!(decode_chunked(raw).unwrap(), "{\"id\":1}\n");
    }

    #[test]
    fn extract_id_ignores_notifications_and_null() {
        assert_eq!(
            extract_id(r#"{"jsonrpc":"2.0","id":1}"#),
            Some(serde_json::json!(1))
        );
        assert_eq!(
            extract_id(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
            None
        );
        assert_eq!(extract_id(r#"{"jsonrpc":"2.0","id":null}"#), None);
    }
}

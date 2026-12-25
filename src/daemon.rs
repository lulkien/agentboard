//! `agentboard daemon`: the twelve MCP tools over streamable HTTP, one process, one
//! open board. The actor is the URL segment in `/mcp/<actor>`; the project is the
//! tool argument, else `?project=ID` on that URL, else the whole board.
//!
//! The port is also a browser-reachable write surface, so one guard runs before
//! every route: non-wildcard binds require `Host` and any `Origin` to match the
//! bound address or loopback, wildcard binds allow LAN read-only dashboard traffic
//! on the bound port, and `/mcp` answers loopback peers plus `--allow-mcp-ip` only.
//!
//! The dashboard is three embedded files (`dashboard/`). Every page path answers
//! the same `index.html`; `app.js` fetches the JSON API for that path and builds
//! the DOM. Stateless plain GET pages: no client router, no write route.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rust_embed::RustEmbed;

mod api;

use crate::server::{Board as McpBoard, RequestScope};
use crate::store::Board;

/// The dashboard files, compiled into the binary (also in debug builds).
#[derive(RustEmbed)]
#[folder = "dashboard/"]
struct Assets;

const CSP: &str = "default-src 'none'; style-src 'self'; script-src 'self'; connect-src 'self'; img-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

type Mcp = StreamableHttpService<McpBoard, NeverSessionManager>;

#[derive(Clone)]
struct App {
    mcp: Mcp,
    board: Arc<Board>,
}

#[derive(Clone)]
struct GuardState {
    bound: SocketAddr,
    allow_mcp_ips: Arc<HashSet<IpAddr>>,
}

#[cfg(test)]
pub(crate) fn epics_json_for_test(board: &Board, project: Option<u64>) -> serde_json::Value {
    api::epics_json_for_test(board, project)
}

/// Serve until the process is killed. `board` is the one open handle that every
/// request shares.
pub async fn serve(
    board: Board,
    address: SocketAddr,
    allow_non_loopback: bool,
    allow_mcp_ip: Vec<IpAddr>,
) -> Result<(), String> {
    if !address.ip().is_loopback() && !allow_non_loopback {
        return Err(
            "daemon binding to a non-loopback address requires --allow-non-loopback".into(),
        );
    }
    let allow_mcp_ips = Arc::new(validate_allow_mcp_ips(allow_mcp_ip)?);
    let board = Arc::new(board);
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|e| format!("daemon bind: {e}"))?;
    let bound = listener
        .local_addr()
        .map_err(|e| format!("daemon bound address: {e}"))?;
    let instance = board.metadata().map_err(|e| e.to_string())?.instance_id;
    println!(
        "agentboard daemon listening on http://{bound} board {} instance {instance}",
        board.path().display()
    );
    let app = router(board, bound, allow_mcp_ips);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .map_err(|e| format!("daemon: {e}"))
}

fn router(board: Arc<Board>, bound: SocketAddr, allow_mcp_ips: Arc<HashSet<IpAddr>>) -> Router {
    // Stateless: a resident process must not accumulate sessions from seats that
    // die without closing one, and the tools never push notifications. The guard
    // below owns the Host check, so rmcp's own list is switched off.
    let server = McpBoard::new(Arc::clone(&board));
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .disable_allowed_hosts();
    let mcp = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    Router::new()
        .route("/mcp", any(mcp_header_request))
        .route("/mcp/{actor}", any(mcp_request))
        .route("/", get(shell))
        .route("/epics", get(shell))
        .route("/tasks", get(shell))
        .route("/tasks/{id}", get(shell))
        .route("/feed", get(shell))
        .route("/assets/{name}", get(asset))
        .route("/api/health", get(health))
        .route("/api/board", get(api::board))
        .route("/api/epics", get(api::epics))
        .route("/api/tasks", get(api::tasks))
        .route("/api/tasks/{id}", get(api::task))
        .route("/api/feed", get(api::feed))
        .route("/api/projects", get(api::projects))
        .layer(middleware::from_fn(api_get_only))
        .layer(middleware::from_fn_with_state(
            GuardState {
                bound,
                allow_mcp_ips,
            },
            guard,
        ))
        .layer(middleware::from_fn(browser_headers))
        .with_state(App { mcp, board })
}

async fn shell() -> Response {
    file("index.html")
}

/// `index.html` is only reachable as a page, never as an asset.
async fn asset(Path(name): Path<String>) -> Response {
    if name == "index.html" {
        return StatusCode::NOT_FOUND.into_response();
    }
    file(&name)
}

fn file(name: &str) -> Response {
    let Some(found) = Assets::get(name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let content_type = match name.rsplit_once('.').map(|(_, extension)| extension) {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        _ => "application/octet-stream",
    };
    (
        [(header::CONTENT_TYPE, content_type)],
        found.data.into_owned(),
    )
        .into_response()
}

/// Everything a browser can load, guard refusals included, is uncacheable, never
/// sniffed, sends no referrer and may only load our own files. `/mcp` is for
/// agents, not browsers, and keeps rmcp's headers.
async fn browser_headers(request: Request, next: Next) -> Response {
    let browser = !request.uri().path().starts_with("/mcp");
    let mut response = next.run(request).await;
    if browser {
        let headers = response.headers_mut();
        headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
        headers.insert(header::REFERRER_POLICY, "no-referrer".parse().unwrap());
        headers.insert(header::CONTENT_SECURITY_POLICY, CSP.parse().unwrap());
    }
    response
}

async fn mcp_request(
    State(app): State<App>,
    Path(actor): Path<String>,
    request: Request,
) -> Response {
    if actor.trim().is_empty() {
        return StatusCode::NOT_FOUND.into_response();
    }
    if let Err(err) = crate::domain::validate_canonical_actor(&actor) {
        return (StatusCode::BAD_REQUEST, err.to_string()).into_response();
    }
    mcp_request_as(State(app), actor, request).await
}

async fn mcp_header_request(State(app): State<App>, request: Request) -> Response {
    let actor = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    let Some(actor) = actor.filter(|actor| !actor.contains("${")) else {
        return (
            StatusCode::BAD_REQUEST,
            "set AGENTBOARD_ACTOR and send Authorization: Bearer <actor>",
        )
            .into_response();
    };
    if let Err(err) = crate::domain::validate_canonical_actor(actor) {
        return (
            StatusCode::BAD_REQUEST,
            format!("invalid AGENTBOARD_ACTOR: {err}; send Authorization: Bearer <actor>"),
        )
            .into_response();
    }
    mcp_request_as(State(app), actor.to_owned(), request).await
}

async fn mcp_request_as(State(app): State<App>, actor: String, mut request: Request) -> Response {
    let project = match crate::routes::parse("/", request.uri().query().unwrap_or("")) {
        Ok(route) => route.filters.project,
        Err(_) => return (StatusCode::BAD_REQUEST, "invalid query").into_response(),
    };
    request
        .extensions_mut()
        .insert(RequestScope { actor, project });
    app.mcp.handle(request).await.map(Body::new)
}

async fn health(State(app): State<App>) -> Response {
    let read = app
        .board
        .metadata()
        .and_then(|metadata| Ok((metadata, app.board.cursor_now()?, app.board.map_usage()?)));
    match read {
        Ok((metadata, cursor, map)) => axum::Json(serde_json::json!({
            "board": app.board.path().display().to_string(),
            "instance": metadata.instance_id,
            "cursor": cursor.encode(),
            "map": {"used_bytes": map.used_bytes, "size_bytes": map.size_bytes},
        }))
        .into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response(),
    }
}

/// axum answers HEAD from a GET route; the API is GET only, so HEAD is 405 too.
async fn api_get_only(request: Request, next: Next) -> Response {
    if request.method() == Method::HEAD && request.uri().path().starts_with("/api/") {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    next.run(request).await
}

fn validate_allow_mcp_ips(ips: Vec<IpAddr>) -> Result<HashSet<IpAddr>, String> {
    let mut allowed = HashSet::with_capacity(ips.len());
    for ip in ips {
        let canonical = ip.to_canonical();
        if canonical.is_unspecified() {
            return Err(format!(
                "--allow-mcp-ip refuses the unspecified address {ip}; name a specific peer IP"
            ));
        }
        allowed.insert(canonical);
    }
    Ok(allowed)
}

fn mcp_peer_allowed(peer: IpAddr, allow_mcp_ips: &HashSet<IpAddr>) -> bool {
    let ip = peer.to_canonical();
    ip.is_loopback() || allow_mcp_ips.contains(&ip)
}

fn parse_host_authority(host: &str) -> Option<(&str, Option<u16>)> {
    let host = host.trim();
    if host.is_empty()
        || host
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '@' | '\\'))
    {
        return None;
    }
    if let Some(rest) = host.strip_prefix('[') {
        let (addr, after) = rest.split_once(']')?;
        addr.parse::<Ipv6Addr>().ok()?;
        let port = if after.is_empty() {
            None
        } else {
            let raw_port = after.strip_prefix(':')?;
            if raw_port.is_empty() || !raw_port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some(raw_port.parse::<u16>().ok()?)
        };
        return Some((addr, port));
    }
    if let Some((name, raw_port)) = host.split_once(':') {
        if name.is_empty()
            || raw_port.contains(':')
            || raw_port.is_empty()
            || !raw_port.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let port = raw_port.parse::<u16>().ok()?;
        return Some((name, Some(port)));
    }
    Some((host, None))
}

fn is_loopback_host(name: &str) -> bool {
    name.eq_ignore_ascii_case("localhost")
        || name
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.to_canonical().is_loopback())
}

fn wildcard_host_allowed(host: &str, bound: SocketAddr) -> bool {
    parse_host_authority(host).is_some_and(|(_, port)| port.is_none_or(|p| p == bound.port()))
}

fn loopback_host_allowed(host: &str, bound: SocketAddr) -> bool {
    host_allowed(host, bound)
        || parse_host_authority(host).is_some_and(|(name, port)| {
            is_loopback_host(name) && port.is_none_or(|p| p == bound.port())
        })
}

fn origin_port_matches(port: Option<u16>, bound: SocketAddr) -> bool {
    port == Some(bound.port()) || (port.is_none() && bound.port() == 80)
}

fn loopback_origin_allowed(origin: &str, bound: SocketAddr) -> bool {
    origin_allowed(origin, bound)
        || origin
            .strip_prefix("http://")
            .and_then(parse_host_authority)
            .is_some_and(|(name, port)| origin_port_matches(port, bound) && is_loopback_host(name))
}

fn wildcard_origin_allowed(origin: &str, req_host: &str, bound: SocketAddr) -> bool {
    let Some((origin_host, origin_port)) = origin
        .strip_prefix("http://")
        .and_then(parse_host_authority)
    else {
        return false;
    };
    if !origin_port_matches(origin_port, bound) {
        return false;
    }
    if is_loopback_host(origin_host) {
        return true;
    }
    parse_host_authority(req_host)
        .is_some_and(|(host_name, _)| origin_host.eq_ignore_ascii_case(host_name))
}

fn check_guard(
    path: &str,
    peer: IpAddr,
    host: Option<&str>,
    origin: Option<&str>,
    bound: SocketAddr,
    allow_mcp_ips: &HashSet<IpAddr>,
) -> Result<(), (StatusCode, &'static str)> {
    let is_mcp = path.starts_with("/mcp");
    if is_mcp && !mcp_peer_allowed(peer, allow_mcp_ips) {
        return Err((
            StatusCode::FORBIDDEN,
            "mcp serves loopback and --allow-mcp-ip peers only",
        ));
    }
    let is_wildcard = bound.ip().to_canonical().is_unspecified();
    let peer_loopback = is_loopback(peer);
    let Some(host) = host else {
        return Err((StatusCode::MISDIRECTED_REQUEST, "misdirected request"));
    };
    let host_ok = if is_wildcard {
        if is_mcp && peer_loopback {
            loopback_host_allowed(host, bound)
        } else {
            wildcard_host_allowed(host, bound)
        }
    } else {
        host_allowed(host, bound)
    };
    if !host_ok {
        return Err((StatusCode::MISDIRECTED_REQUEST, "misdirected request"));
    }
    if let Some(origin) = origin {
        let origin_ok = if is_wildcard {
            if is_mcp && peer_loopback {
                loopback_origin_allowed(origin, bound)
            } else {
                wildcard_origin_allowed(origin, host, bound)
            }
        } else {
            origin_allowed(origin, bound)
        };
        if !origin_ok {
            return Err((StatusCode::FORBIDDEN, "foreign origin"));
        }
    }
    Ok(())
}

/// Runs before every route.
async fn guard(
    State(state): State<GuardState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    let host = match headers.get(header::HOST) {
        Some(value) => match value.to_str() {
            Ok(host) => Some(host),
            Err(_) => {
                return (StatusCode::MISDIRECTED_REQUEST, "misdirected request").into_response();
            }
        },
        None => None,
    };
    let origin = match headers.get(header::ORIGIN) {
        Some(value) => match value.to_str() {
            Ok(origin) => Some(origin),
            Err(_) => return (StatusCode::FORBIDDEN, "foreign origin").into_response(),
        },
        None => None,
    };
    if let Err(err) = check_guard(
        request.uri().path(),
        peer.ip(),
        host,
        origin,
        state.bound,
        &state.allow_mcp_ips,
    ) {
        return err.into_response();
    }
    next.run(request).await
}

/// An `Origin` is ours when it is `http://` plus an allowed host. A browser omits
/// the port of the scheme default, so a bare host means port 80, which is ours
/// only when the daemon is bound to 80.
fn origin_allowed(origin: &str, bound: SocketAddr) -> bool {
    let Some(authority) = origin.strip_prefix("http://") else {
        return false;
    };
    let explicit_port = if authority.starts_with('[') {
        authority.contains("]:")
    } else {
        authority.contains(':')
    };
    (explicit_port || bound.port() == 80) && host_allowed(authority, bound)
}

fn is_loopback(ip: IpAddr) -> bool {
    ip.to_canonical().is_loopback()
}

pub fn host_allowed(host: &str, bound_address: SocketAddr) -> bool {
    let host = host.trim();
    if host
        .parse::<SocketAddr>()
        .is_ok_and(|candidate| candidate == bound_address)
    {
        return true;
    }
    let bare_ip = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host);
    if bare_ip
        .parse::<IpAddr>()
        .is_ok_and(|candidate| candidate == bound_address.ip())
    {
        return true;
    }
    let (name, port) = match host.rsplit_once(':') {
        Some((name, raw_port)) if !name.contains(':') => {
            let Ok(port) = raw_port.parse::<u16>() else {
                return false;
            };
            (name, Some(port))
        }
        _ => (host, None),
    };
    if port.is_some_and(|port| port != bound_address.port()) {
        return false;
    }
    name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_serves_loopback_peers_only() {
        for ip in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
            assert!(is_loopback(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["192.168.1.9", "10.0.0.1", "2001:db8::1", "::ffff:10.0.0.1"] {
            assert!(!is_loopback(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn origin_port_must_be_ours() {
        let bound: SocketAddr = "127.0.0.1:8765".parse().unwrap();
        for ok in ["http://127.0.0.1:8765", "http://localhost:8765"] {
            assert!(origin_allowed(ok, bound), "{ok}");
        }
        for bad in [
            "http://localhost",
            "http://127.0.0.1",
            "http://localhost:80",
            "http://localhost:9",
            "https://localhost:8765",
            "null",
            "http://evil.example",
        ] {
            assert!(!origin_allowed(bad, bound), "{bad}");
        }
        let eighty: SocketAddr = "127.0.0.1:80".parse().unwrap();
        assert!(origin_allowed("http://localhost", eighty));
    }

    #[test]
    fn host_must_be_ours() {
        let bound: SocketAddr = "127.0.0.1:8765".parse().unwrap();
        for ok in ["127.0.0.1:8765", "localhost:8765", "LOCALHOST", "127.0.0.1"] {
            assert!(host_allowed(ok, bound), "{ok}");
        }
        for bad in ["evil.example", "localhost:9", "evil.example:8765", ""] {
            assert!(!host_allowed(bad, bound), "{bad}");
        }
    }

    #[test]
    fn validate_allow_mcp_ips_canonicalizes_and_refuses_unspecified() {
        let allowed = validate_allow_mcp_ips(vec![
            "192.0.2.10".parse().unwrap(),
            "::ffff:198.51.100.2".parse().unwrap(),
            "2001:db8::1".parse().unwrap(),
        ])
        .unwrap();
        assert!(allowed.contains(&"192.0.2.10".parse::<IpAddr>().unwrap()));
        assert!(allowed.contains(&"198.51.100.2".parse::<IpAddr>().unwrap()));
        assert!(allowed.contains(&"2001:db8::1".parse::<IpAddr>().unwrap()));
        for bad in ["0.0.0.0", "::", "::ffff:0.0.0.0"] {
            let err = validate_allow_mcp_ips(vec![bad.parse().unwrap()]).unwrap_err();
            assert!(err.contains("unspecified"), "{bad}: {err}");
            assert!(err.contains(bad), "{bad}: {err}");
        }
    }

    #[test]
    fn mcp_peer_allowlist_matches_canonical_ip() {
        let allowed = validate_allow_mcp_ips(vec![
            "192.0.2.10".parse().unwrap(),
            "2001:db8::1".parse().unwrap(),
        ])
        .unwrap();
        for ok in [
            "127.0.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "192.0.2.10",
            "::ffff:192.0.2.10",
            "2001:db8::1",
        ] {
            assert!(mcp_peer_allowed(ok.parse().unwrap(), &allowed), "{ok}");
        }
        for bad in ["192.0.2.11", "10.0.0.1", "::ffff:10.0.0.1", "2001:db8::2"] {
            assert!(!mcp_peer_allowed(bad.parse().unwrap(), &allowed), "{bad}");
        }
    }

    #[test]
    fn parse_host_authority_handles_ipv4_dns_and_bracketed_ipv6() {
        assert_eq!(
            parse_host_authority("192.168.1.50:8765"),
            Some(("192.168.1.50", Some(8765)))
        );
        assert_eq!(parse_host_authority("board.lan"), Some(("board.lan", None)));
        assert_eq!(
            parse_host_authority("[::1]:8765"),
            Some(("::1", Some(8765)))
        );
        assert_eq!(parse_host_authority("[::1]"), Some(("::1", None)));
        assert_eq!(
            parse_host_authority("[::1]:9999"),
            Some(("::1", Some(9999)))
        );
        for bad in [
            "",
            "   ",
            "bad/host",
            "bad host:8765",
            "user@host:8765",
            "host?x=1",
            "host#frag",
            "host\\path",
            "::1",
            "2001:db8::1:8765",
            "[invalid]:8765",
            "[::1]:",
            "[::1]extra",
            "host:",
            "host:notaport",
            "host:99999",
        ] {
            assert_eq!(parse_host_authority(bad), None, "{bad}");
        }
    }

    #[test]
    fn wildcard_and_loopback_host_origin_helpers() {
        let bound_v4: SocketAddr = "0.0.0.0:8765".parse().unwrap();
        let bound_v6: SocketAddr = "[::]:8765".parse().unwrap();
        let bound_80: SocketAddr = "0.0.0.0:80".parse().unwrap();

        for ok in [
            "192.168.1.50:8765",
            "board.lan:8765",
            "board.lan",
            "[::1]:8765",
            "[::1]",
        ] {
            assert!(wildcard_host_allowed(ok, bound_v4), "{ok}");
        }
        for bad in ["192.168.1.50:9999", "[::1]:9999", "bad/host", ""] {
            assert!(!wildcard_host_allowed(bad, bound_v4), "{bad}");
        }

        for ok in [
            "localhost:8765",
            "LOCALHOST",
            "127.0.0.1:8765",
            "[::1]:8765",
            "[::1]",
            "0.0.0.0:8765",
        ] {
            assert!(loopback_host_allowed(ok, bound_v4), "v4 {ok}");
        }
        for ok in [
            "localhost:8765",
            "127.0.0.1:8765",
            "[::1]:8765",
            "[::1]",
            "[::]:8765",
        ] {
            assert!(loopback_host_allowed(ok, bound_v6), "v6 {ok}");
        }
        for bad in [
            "evil.example",
            "192.168.1.50:8765",
            "[::1]:9999",
            "127.0.0.1:9999",
        ] {
            assert!(!loopback_host_allowed(bad, bound_v4), "v4 {bad}");
            assert!(!loopback_host_allowed(bad, bound_v6), "v6 {bad}");
        }

        assert!(loopback_origin_allowed("http://127.0.0.1:8765", bound_v4));
        assert!(loopback_origin_allowed("http://localhost:8765", bound_v4));
        assert!(loopback_origin_allowed("http://[::1]:8765", bound_v6));
        assert!(!loopback_origin_allowed("http://[::1]", bound_v6));
        assert!(!loopback_origin_allowed(
            "http://192.168.1.50:8765",
            bound_v6
        ));
        assert!(!loopback_origin_allowed(
            "http://evil.example:8765",
            bound_v4
        ));
        assert!(loopback_origin_allowed("http://[::1]", bound_80));

        assert!(wildcard_origin_allowed(
            "http://192.168.1.50:8765",
            "192.168.1.50:8765",
            bound_v4
        ));
        assert!(wildcard_origin_allowed(
            "http://127.0.0.1:8765",
            "192.168.1.50:8765",
            bound_v4
        ));
        assert!(wildcard_origin_allowed(
            "http://[::1]:8765",
            "192.168.1.50:8765",
            bound_v6
        ));
        assert!(wildcard_origin_allowed(
            "http://board.lan",
            "board.lan",
            bound_80
        ));
        assert!(!wildcard_origin_allowed(
            "http://192.168.1.50",
            "192.168.1.50:8765",
            bound_v4
        ));
        assert!(!wildcard_origin_allowed(
            "http://evil.example:8765",
            "192.168.1.50:8765",
            bound_v4
        ));
        assert!(!wildcard_origin_allowed(
            "https://192.168.1.50:8765",
            "192.168.1.50:8765",
            bound_v4
        ));
        assert!(!wildcard_origin_allowed(
            "null",
            "192.168.1.50:8765",
            bound_v4
        ));
    }

    #[test]
    fn check_guard_covers_wildcard_allowlist_and_strict_modes() {
        let empty = HashSet::new();
        let allow = validate_allow_mcp_ips(vec![
            "192.0.2.10".parse().unwrap(),
            "2001:db8::1".parse().unwrap(),
        ])
        .unwrap();
        let bound_v4: SocketAddr = "0.0.0.0:8765".parse().unwrap();
        let bound_v6: SocketAddr = "[::]:8765".parse().unwrap();
        let bound_strict: SocketAddr = "192.168.1.50:8765".parse().unwrap();

        // Wildcard read-only allows LAN Host and matching/loopback Origin.
        assert_eq!(
            check_guard(
                "/api/health",
                "192.0.2.55".parse().unwrap(),
                Some("192.168.1.50:8765"),
                Some("http://192.168.1.50:8765"),
                bound_v4,
                &empty
            ),
            Ok(())
        );
        assert_eq!(
            check_guard(
                "/",
                "192.0.2.55".parse().unwrap(),
                Some("board.lan:8765"),
                Some("http://127.0.0.1:8765"),
                bound_v4,
                &empty
            ),
            Ok(())
        );
        assert_eq!(
            check_guard(
                "/api/health",
                "192.0.2.55".parse().unwrap(),
                Some("192.168.1.50:9999"),
                None,
                bound_v4,
                &empty
            )
            .unwrap_err()
            .0,
            StatusCode::MISDIRECTED_REQUEST
        );
        assert_eq!(
            check_guard(
                "/api/health",
                "192.0.2.55".parse().unwrap(),
                None,
                None,
                bound_v4,
                &empty
            )
            .unwrap_err()
            .0,
            StatusCode::MISDIRECTED_REQUEST
        );
        assert_eq!(
            check_guard(
                "/api/health",
                "192.0.2.55".parse().unwrap(),
                Some("192.168.1.50:8765"),
                Some("http://evil.example"),
                bound_v4,
                &empty
            )
            .unwrap_err()
            .0,
            StatusCode::FORBIDDEN
        );

        // /mcp refuses non-allowlisted peers with 403.
        assert_eq!(
            check_guard(
                "/mcp/analyst",
                "192.0.2.55".parse().unwrap(),
                Some("192.168.1.50:8765"),
                None,
                bound_v4,
                &empty
            )
            .unwrap_err()
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            check_guard(
                "/mcp",
                "192.0.2.55".parse().unwrap(),
                Some("127.0.0.1:8765"),
                None,
                bound_v4,
                &allow
            )
            .unwrap_err()
            .0,
            StatusCode::FORBIDDEN
        );

        // /mcp allows allowlisted remote peer (including IPv4-mapped IPv6) on wildcard bind,
        // still enforcing port and Origin.
        assert_eq!(
            check_guard(
                "/mcp/analyst",
                "::ffff:192.0.2.10".parse().unwrap(),
                Some("192.168.1.50:8765"),
                Some("http://192.168.1.50:8765"),
                bound_v4,
                &allow
            ),
            Ok(())
        );
        assert_eq!(
            check_guard(
                "/mcp/analyst",
                "192.0.2.10".parse().unwrap(),
                Some("192.168.1.50:9999"),
                None,
                bound_v4,
                &allow
            )
            .unwrap_err()
            .0,
            StatusCode::MISDIRECTED_REQUEST
        );
        assert_eq!(
            check_guard(
                "/mcp/analyst",
                "192.0.2.10".parse().unwrap(),
                Some("192.168.1.50:8765"),
                Some("http://evil.example:8765"),
                bound_v4,
                &allow
            )
            .unwrap_err()
            .0,
            StatusCode::FORBIDDEN
        );

        // /mcp loopback peer on wildcard bind strictly checks loopback Host/Origin (DNS rebinding).
        assert_eq!(
            check_guard(
                "/mcp/analyst",
                "::1".parse().unwrap(),
                Some("[::1]:8765"),
                Some("http://[::1]:8765"),
                bound_v6,
                &empty
            ),
            Ok(())
        );
        for bad_host in ["evil.example", "192.168.1.50:8765", "[::1]:9999"] {
            assert_eq!(
                check_guard(
                    "/mcp/analyst",
                    "::1".parse().unwrap(),
                    Some(bad_host),
                    None,
                    bound_v6,
                    &empty
                )
                .unwrap_err()
                .0,
                StatusCode::MISDIRECTED_REQUEST,
                "{bad_host}"
            );
        }
        assert_eq!(
            check_guard(
                "/mcp/analyst",
                "127.0.0.1".parse().unwrap(),
                Some("127.0.0.1:8765"),
                Some("http://192.168.1.50:8765"),
                bound_v4,
                &empty
            )
            .unwrap_err()
            .0,
            StatusCode::FORBIDDEN
        );

        // Non-wildcard bind keeps strict Host/Origin unchanged even for allowlisted peer.
        assert_eq!(
            check_guard(
                "/api/health",
                "192.0.2.55".parse().unwrap(),
                Some("board.lan:8765"),
                None,
                bound_strict,
                &empty
            )
            .unwrap_err()
            .0,
            StatusCode::MISDIRECTED_REQUEST
        );
        assert_eq!(
            check_guard(
                "/mcp/analyst",
                "192.0.2.10".parse().unwrap(),
                Some("board.lan:8765"),
                None,
                bound_strict,
                &allow
            )
            .unwrap_err()
            .0,
            StatusCode::MISDIRECTED_REQUEST
        );
        assert_eq!(
            check_guard(
                "/mcp/analyst",
                "192.0.2.10".parse().unwrap(),
                Some("192.168.1.50:8765"),
                None,
                bound_strict,
                &allow
            ),
            Ok(())
        );
    }
}

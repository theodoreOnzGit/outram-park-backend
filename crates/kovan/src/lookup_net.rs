//! The network behind identifier lookup (GitHub #756): the ONE place kovan
//! sends the requests `kovan_literature::zotero::search` asks for.
//!
//! The Codegen dependency manager's crates.io requests (gh:#2185) use the
//! same backend, through [`HttpBackend::for_agent`].
//!
//! **Network is opt-in.** Nothing here runs unless the user asks for a
//! lookup (`kovan-cli zotero lookup`, `kovan-cli lit import --lookup`).
//! The library stays network-free and wasm32-clean: it hands this module an
//! [`HttpRequest`] and gets back an [`HttpResponse`] or a [`FetchError`].
//!
//! ```text
//! LookupSession::run_with(|req| backend.fetch(req))
//!     HttpBackend::Native  -- ureq (rustls, no OpenSSL; connect 10 s,
//!                             read/write 30 s, 10 redirects, 10 MB cap)
//!     HttpBackend::Disabled -- every request -> FetchError::Unsupported
//!                             (a build without the `lookup-net` feature)
//! ```
//!
//! A browser (web-kovan, wasm32) does not use this module: it drives
//! `LookupSession::step` / `answer` with `fetch()` itself (follow-up issue).
//!
//! Every failure is a value; nothing here panics or waits without a timeout.

use kovan_literature::zotero::search::{FetchError, HttpRequest, HttpResponse};

/// The `User-Agent` kovan sends: it names the tool, as DATA_POLICY.md and
/// the services' guidelines ask. With a user-supplied email (never a
/// hard-coded one) it carries `mailto:` for Crossref's polite pool.
pub fn user_agent(mailto: Option<&str>) -> String {
    let mut ua = format!(
        "kovan/{} (Zotero identifier-lookup port; +https://github.com/theodoreOnzGit/outram-park-backend",
        env!("CARGO_PKG_VERSION")
    );
    if let Some(m) = mailto.filter(|m| !m.trim().is_empty()) {
        ua.push_str("; mailto:");
        ua.push_str(m.trim());
    }
    ua.push(')');
    ua
}

/// Largest response accepted (the translation-server's
/// `httpMaxResponseSize` is 10 MB).
pub const MAX_RESPONSE_BYTES: u64 = 10 * 1024 * 1024;

/// How requests are sent. An enum, not a trait object: one variant per
/// backend.
pub enum HttpBackend {
    /// Native HTTP(S) through `ureq` with rustls.
    #[cfg(all(feature = "lookup-net", not(target_os = "android")))]
    Native(NativeHttp),
    /// No network backend in this build: every request fails with
    /// [`FetchError::Unsupported`] carrying this reason.
    Disabled(String),
}

impl HttpBackend {
    /// The backend this build has: native when the `lookup-net` feature is
    /// on, else disabled.
    pub fn for_this_build(mailto: Option<&str>) -> HttpBackend {
        #[cfg(all(feature = "lookup-net", not(target_os = "android")))]
        {
            HttpBackend::Native(NativeHttp::new(&user_agent(mailto)))
        }
        #[cfg(not(all(feature = "lookup-net", not(target_os = "android"))))]
        {
            let _ = mailto;
            HttpBackend::Disabled(if cfg!(target_os = "android") {
                "network lookup is not built for Android yet (rustls's ring needs the NDK C compiler)"
                    .to_owned()
            } else {
                "this kovan was built without the `lookup-net` feature".to_owned()
            })
        }
    }

    /// [`HttpBackend::for_this_build`] under another `User-Agent`, for
    /// services that are not the identifier lookup.
    pub fn for_agent(user_agent: &str) -> HttpBackend {
        match HttpBackend::for_this_build(None) {
            #[cfg(all(feature = "lookup-net", not(target_os = "android")))]
            HttpBackend::Native(_) => HttpBackend::Native(NativeHttp::new(user_agent)),
            other => {
                let _ = user_agent;
                other
            }
        }
    }

    /// A backend for an address the researcher or a web page supplied: it
    /// connects only to public addresses (see [`is_public_address`]), on
    /// the first request and on every redirect, and gives up after a
    /// minute. Disabled where [`HttpBackend::for_this_build`] is.
    pub fn public_web(user_agent: &str) -> HttpBackend {
        match HttpBackend::for_this_build(None) {
            #[cfg(all(feature = "lookup-net", not(target_os = "android")))]
            HttpBackend::Native(_) => HttpBackend::Native(NativeHttp::public_only(user_agent, is_public_address)),
            other => {
                let _ = user_agent;
                other
            }
        }
    }

    /// Send `req`.
    pub fn fetch(&self, req: &HttpRequest) -> Result<HttpResponse, FetchError> {
        match self {
            #[cfg(all(feature = "lookup-net", not(target_os = "android")))]
            HttpBackend::Native(n) => n.fetch(req),
            HttpBackend::Disabled(why) => {
                let _ = req;
                Err(FetchError::Unsupported(why.clone()))
            }
        }
    }
}

/// Whether `ip` is an ordinary public address: not this computer, a private
/// or link-local network, carrier-grade NAT, multicast, or a reserved or
/// documentation range. An IPv6 address carrying an IPv4 one (mapped,
/// NAT64, 6to4) is judged by the IPv4 one as well.
pub fn is_public_address(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || a == 0
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (b == 18 || b == 19))
                || a >= 240)
        }
        std::net::IpAddr::V6(v6) => {
            let s = v6.segments();
            let embedded = |hi: u16, lo: u16| {
                let ([a, b], [c, d]) = (hi.to_be_bytes(), lo.to_be_bytes());
                is_public_address(std::net::IpAddr::V4(std::net::Ipv4Addr::new(a, b, c, d)))
            };
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_address(std::net::IpAddr::V4(v4));
            }
            if s[0] == 0x64 && s[1] == 0xff9b {
                return s[2..6] == [0, 0, 0, 0] && embedded(s[6], s[7]);
            }
            if s[0] == 0x2002 {
                return embedded(s[1], s[2]);
            }
            // Only the global unicast block, less the documentation range.
            (s[0] & 0xe000) == 0x2000 && !(s[0] == 0x2001 && s[1] == 0xdb8)
        }
    }
}

/// Native HTTP(S).
#[cfg(all(feature = "lookup-net", not(target_os = "android")))]
pub struct NativeHttp {
    agent: ureq::Agent,
    user_agent: String,
}

#[cfg(all(feature = "lookup-net", not(target_os = "android")))]
impl NativeHttp {
    /// [`NativeHttp::new`] that resolves a host only to addresses `allow`
    /// accepts, and bounds the whole request. The resolver runs for every
    /// connection, so a redirect is checked like the first address. A host
    /// with any refused address is refused.
    fn public_only(user_agent: &str, allow: fn(std::net::IpAddr) -> bool) -> NativeHttp {
        use std::net::{SocketAddr, ToSocketAddrs};
        use std::time::Duration;
        let resolve = move |netloc: &str| -> std::io::Result<Vec<SocketAddr>> {
            let found: Vec<SocketAddr> = match netloc.to_socket_addrs() {
                Ok(a) => a.collect(),
                Err(e) => return Err(e),
            };
            if found.iter().all(|a| allow(a.ip())) {
                Ok(found)
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "refused: the address is on this computer or a private network",
                ))
            }
        };
        let agent = ureq::AgentBuilder::new()
            .resolver(resolve)
            .timeout_connect(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .redirects(10)
            .build();
        NativeHttp {
            agent,
            user_agent: user_agent.to_owned(),
        }
    }

    /// An agent with connect/read/write timeouts and a redirect limit.
    pub fn new(user_agent: &str) -> NativeHttp {
        use std::time::Duration;
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(30))
            .timeout_write(Duration::from_secs(30))
            .redirects(10)
            .build();
        NativeHttp {
            agent,
            user_agent: user_agent.to_owned(),
        }
    }

    /// Send `req`; a non-2xx status is a response, not an error (the
    /// library applies Zotero's success-code rules).
    pub fn fetch(&self, req: &HttpRequest) -> Result<HttpResponse, FetchError> {
        let mut r = self
            .agent
            .request(&req.method, &req.url)
            .set("User-Agent", &self.user_agent);
        for (k, v) in &req.headers {
            r = r.set(k, v);
        }
        let result = match &req.body {
            Some(b) => r.send_string(b),
            None => r.call(),
        };
        let resp = match result {
            Ok(resp) => resp,
            Err(ureq::Error::Status(_, resp)) => resp,
            Err(ureq::Error::Transport(t)) => return Err(transport_error(&t)),
        };
        let status = resp.status();
        let url = resp.get_url().to_owned();
        let content_type = resp.header("content-type").map(str::to_owned);
        let retry_after = resp.header("retry-after").map(str::to_owned);
        let mut body = Vec::new();
        use std::io::Read;
        resp.into_reader()
            .take(MAX_RESPONSE_BYTES + 1)
            .read_to_end(&mut body)
            .map_err(|e| io_error(&e))?;
        if body.len() as u64 > MAX_RESPONSE_BYTES {
            return Err(FetchError::TooLarge);
        }
        Ok(HttpResponse {
            status,
            url,
            content_type,
            retry_after,
            body,
        })
    }
}

#[cfg(all(feature = "lookup-net", not(target_os = "android")))]
fn io_error(e: &std::io::Error) -> FetchError {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::TimedOut | K::WouldBlock => FetchError::Timeout,
        K::NetworkUnreachable | K::NetworkDown | K::HostUnreachable => FetchError::Offline,
        K::ConnectionRefused | K::ConnectionReset | K::ConnectionAborted | K::NotConnected => {
            FetchError::Connect(e.to_string())
        }
        _ => FetchError::Other(e.to_string()),
    }
}

#[cfg(all(feature = "lookup-net", not(target_os = "android")))]
fn transport_error(t: &ureq::Transport) -> FetchError {
    use std::error::Error;
    // An io::Error underneath tells timeouts and unreachable networks apart.
    let mut src: Option<&(dyn Error + 'static)> = t.source();
    while let Some(e) = src {
        if let Some(io) = e.downcast_ref::<std::io::Error>() {
            return io_error(io);
        }
        src = e.source();
    }
    match t.kind() {
        ureq::ErrorKind::Dns => FetchError::Connect(format!("DNS: {t}")),
        ureq::ErrorKind::ConnectionFailed => FetchError::Connect(t.to_string()),
        _ => FetchError::Other(t.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Addresses on this computer and private networks are not public,
    /// however they are written.
    #[test]
    fn only_public_addresses_are_public() {
        for ip in [
            "127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "0.0.0.0", "100.64.0.1",
            "224.0.0.1", "255.255.255.255", "::1", "::", "fe80::1", "fd00::1", "::ffff:127.0.0.1", "64:ff9b::a00:1",
            "2002:7f00:1::", "ff02::1", "2001:db8::1",
        ] {
            assert!(!is_public_address(ip.parse().expect(ip)), "{ip}");
        }
        for ip in ["8.8.8.8", "93.184.216.34", "2606:4700::1111", "64:ff9b::808:808"] {
            assert!(is_public_address(ip.parse().expect(ip)), "{ip}");
        }
    }

    /// A local server is never reached by the public backend, directly or
    /// through a redirect from an allowed address.
    #[cfg(all(feature = "lookup-net", not(target_os = "android")))]
    #[test]
    fn the_public_backend_refuses_local_addresses_and_redirects_to_them() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = server.local_addr().expect("addr").port();
        let get = |url: String| HttpRequest { method: "GET".to_string(), url, headers: Vec::new(), body: None };

        let direct = HttpBackend::public_web("kovan-test").fetch(&get(format!("http://127.0.0.1:{port}/")));
        assert!(direct.is_err(), "loopback must be refused");
        server.set_nonblocking(true).expect("nonblocking");
        assert!(server.accept().is_err(), "and never connected to");
        server.set_nonblocking(false).expect("blocking");

        // One allowed address, redirecting to a refused one.
        let answer = std::thread::spawn(move || {
            let (mut s, _) = server.accept().expect("accept");
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            let to = format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.2:{port}/secret\r\nContent-Length: 0\r\n\r\n");
            s.write_all(to.as_bytes()).expect("answer");
        });
        let only_first = |ip: std::net::IpAddr| ip == std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
        let followed = NativeHttp::public_only("kovan-test", only_first).fetch(&get(format!("http://127.0.0.1:{port}/")));
        answer.join().expect("server");
        match followed {
            Err(e) => assert!(format!("{e:?}").contains("refused"), "{e:?}"),
            Ok(r) => panic!("followed to {}", r.url),
        }
    }

    #[test]
    fn user_agent_names_the_tool_and_only_a_given_email() {
        let ua = user_agent(None);
        assert!(ua.starts_with("kovan/"));
        assert!(!ua.contains("mailto"));
        assert!(user_agent(Some("a@b.org")).contains("mailto:a@b.org"));
    }

    #[test]
    fn disabled_backend_is_a_typed_error() {
        let b = HttpBackend::Disabled("no network here".into());
        let req = HttpRequest {
            method: "GET".into(),
            url: "https://example.org/".into(),
            headers: vec![],
            body: None,
        };
        assert_eq!(
            b.fetch(&req),
            Err(FetchError::Unsupported("no network here".into()))
        );
    }

    /// Nothing listening on a local port: a connect error, quickly, not a
    /// hang or a panic. (Loopback only; no network.)
    #[cfg(all(feature = "lookup-net", not(target_os = "android")))]
    #[test]
    fn refused_connection_is_a_typed_error() {
        let n = NativeHttp::new(&user_agent(None));
        let req = HttpRequest {
            method: "GET".into(),
            url: "http://127.0.0.1:9/".into(),
            headers: vec![],
            body: None,
        };
        assert!(matches!(
            n.fetch(&req),
            Err(FetchError::Connect(_)) | Err(FetchError::Other(_)) | Err(FetchError::Offline)
        ));
    }
}

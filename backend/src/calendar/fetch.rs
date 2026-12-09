//! SSRF-hardened fetching of administrator-supplied calendar URLs.
//!  - https only, port 443, no credentials in URL, no proxies
//!  - a custom DNS resolver refuses to connect to any non-public address — the check
//!    happens at connection time, so DNS-rebinding tricks don't work
//!  - IP-literal hosts are checked before the request
//!  - redirects followed manually (max 3), each re-validated
//!  - 15 s timeout, 2 MB streamed size cap

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use url::Url;

pub const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct FeedFetchError(pub String);

fn err(s: impl Into<String>) -> FeedFetchError {
    FeedFetchError(s.into())
}

pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_v4(v4);
            }
            let seg0 = v6.segments()[0];
            !(v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                || (seg0 & 0xfe00) == 0xfc00 // unique local fc00::/7
                || (seg0 & 0xffc0) == 0xfe80 // link-local fe80::/10
                || (seg0 == 0x2001 && v6.segments()[1] == 0x0db8) // documentation
                || v6 == Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, 0, 0)) // NAT64 prefix base
        }
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64.0.0/10 CGNAT
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24
        || (o[0] == 198 && (o[1] & 0xfe) == 18) // 198.18.0.0/15
        || o[0] >= 240)
}

/// DNS resolver that only returns public addresses (fails otherwise).
struct PublicOnlyResolver;

impl Resolve for PublicOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 443))
                .await?
                .collect();
            if addrs.is_empty() {
                return Err(format!("could not resolve {host}").into());
            }
            if !addrs.iter().all(|a| is_public_ip(a.ip())) {
                return Err(format!("{host} resolves to a private or reserved address").into());
            }
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

pub fn validate_url(raw: &str) -> Result<Url, FeedFetchError> {
    let u = Url::parse(raw).map_err(|_| err("Invalid URL"))?;
    if u.scheme() != "https" {
        return Err(err("Only https:// calendar URLs are allowed"));
    }
    if u.port().is_some_and(|p| p != 443) {
        return Err(err("Non-standard ports are not allowed"));
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err(err("Credentials in URLs are not allowed"));
    }
    match u.host() {
        Some(url::Host::Ipv4(ip)) if !is_public_ip(IpAddr::V4(ip)) => {
            Err(err("Calendar host is a private or reserved address"))
        }
        Some(url::Host::Ipv6(ip)) if !is_public_ip(IpAddr::V6(ip)) => {
            Err(err("Calendar host is a private or reserved address"))
        }
        None => Err(err("Invalid URL")),
        _ => Ok(u),
    }
}

pub fn build_client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .https_only(true)
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(8))
        .user_agent("LakeviewStay-CalendarSync/1.0")
        .dns_resolver(Arc::new(PublicOnlyResolver))
        .build()
        .expect("http client")
}

/// Abstraction so sync logic can be tested without network.
pub trait FeedSource: Send + Sync {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
    ) -> futures_util::future::BoxFuture<'a, Result<String, FeedFetchError>>;
}

pub struct HttpFeedSource {
    client: reqwest::Client,
}

impl Default for HttpFeedSource {
    fn default() -> Self {
        Self {
            client: build_client(),
        }
    }
}

impl FeedSource for HttpFeedSource {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
    ) -> futures_util::future::BoxFuture<'a, Result<String, FeedFetchError>> {
        Box::pin(fetch_calendar_text(&self.client, url))
    }
}

pub async fn fetch_calendar_text(
    client: &reqwest::Client,
    raw: &str,
) -> Result<String, FeedFetchError> {
    let mut url = validate_url(raw)?;
    for _ in 0..=3 {
        let res = client
            .get(url.clone())
            .header("Accept", "text/calendar, text/plain;q=0.9, */*;q=0.1")
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    err("Calendar feed timed out")
                } else {
                    // Don't echo the full URL (it contains a private token).
                    err(format!(
                        "Could not reach calendar feed ({})",
                        std::error::Error::source(&e)
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| "connection failed".into())
                    ))
                }
            })?;
        let status = res.status();
        if status.is_redirection() {
            let loc = res
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| err(format!("Redirect without location (HTTP {status})")))?;
            url = validate_url(url.join(loc).map_err(|_| err("Bad redirect"))?.as_str())?;
            continue;
        }
        if !status.is_success() {
            return Err(err(format!(
                "Calendar feed returned HTTP {}",
                status.as_u16()
            )));
        }
        if res.content_length().is_some_and(|l| l as usize > MAX_BYTES) {
            return Err(err("Calendar feed is too large"));
        }
        let mut body = Vec::new();
        let mut stream = res.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| err("Calendar feed download failed"))?;
            if body.len() + chunk.len() > MAX_BYTES {
                return Err(err("Calendar feed is too large"));
            }
            body.extend_from_slice(&chunk);
        }
        return Ok(String::from_utf8_lossy(&body).into_owned());
    }
    Err(err("Too many redirects"))
}

/// Hide the secret part of a calendar URL for display (Airbnb URLs embed a private token).
pub fn mask_url(raw: &str) -> String {
    match Url::parse(raw) {
        Ok(u) => {
            let path = u.path();
            let shown: String = if path.chars().count() > 18 {
                format!("{}…", path.chars().take(14).collect::<String>())
            } else {
                path.to_string()
            };
            format!(
                "{}://{}{}{}",
                u.scheme(),
                u.host_str().unwrap_or(""),
                shown,
                if u.query().is_some() { "?…" } else { "" }
            )
        }
        Err(_) => "(invalid URL)".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_addresses() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.20.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "::1",
            "fd00::1",
            "::ffff:127.0.0.1",
            "0.0.0.0",
            "100.64.1.1",
            "fe80::1",
        ] {
            assert!(!is_public_ip(ip.parse().unwrap()), "{ip}");
        }
        assert!(is_public_ip("54.239.28.85".parse().unwrap()));
        assert!(is_public_ip("2a03:2880::1".parse().unwrap()));
    }

    #[test]
    fn validates_urls() {
        assert!(validate_url("http://www.airbnb.com/x.ics").is_err());
        assert!(validate_url("https://127.0.0.1/x.ics").is_err());
        assert!(validate_url("https://169.254.169.254/latest").is_err());
        assert!(validate_url("https://[::1]/x.ics").is_err());
        assert!(validate_url("https://www.airbnb.com:8443/x.ics").is_err());
        assert!(validate_url("https://user:pw@www.airbnb.com/x.ics").is_err());
        assert!(validate_url("https://www.airbnb.com/calendar/ical/123.ics?s=abc").is_ok());
    }

    #[tokio::test]
    async fn resolver_blocks_internal_names() {
        let r = PublicOnlyResolver
            .resolve("localhost".parse().unwrap())
            .await;
        assert!(r.is_err());
    }

    #[test]
    fn masks() {
        assert_eq!(
            mask_url("https://www.airbnb.com/calendar/ical/123456789.ics?s=secret"),
            "https://www.airbnb.com/calendar/ical…?…"
        );
    }
}

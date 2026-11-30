//! Binary GET with a bounded redirect chain.
//!
//! Mirrors `app.http.client/req-with-redirects` for the media download of
//! `create-file-media-object-from-url`: up to `max_redirects` hops, every hop
//! validated against the SSRF policy, and at most `max_body` bytes kept in
//! memory. The response stays binary because an image is not UTF-8 text.

use std::time::Duration;

use async_trait::async_trait;
use url::{Host, Url};

use crate::transport::{classify, HttpHeader, ReqwestTransport, TransportError};

/// One binary GET.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchRequest {
    /// Absolute `http` or `https` URI.
    pub uri: String,
    /// Timeout of one hop, matching the per-request timeout of the client.
    pub timeout: Duration,
    /// Redirects to follow before returning the 3xx response as-is.
    pub max_redirects: usize,
    /// Bytes to keep. Anything beyond is dropped, like Clojure writing
    /// exactly `content-length` bytes.
    pub max_body: usize,
}

/// One binary response after the redirect chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchResponse {
    /// Status code of the last hop.
    pub status: u16,
    /// Response headers with lower-case names.
    pub headers: Vec<HttpHeader>,
    /// At most [`FetchRequest::max_body`] bytes.
    pub body: Vec<u8>,
    /// Whether the body was cut at `max_body`.
    pub truncated: bool,
}

impl FetchResponse {
    /// Read one header by its lower-case name.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Perform one binary GET.
#[async_trait]
pub trait BinaryTransport: Send + Sync {
    /// Fetch `request.uri`, following redirects up to the request limit.
    ///
    /// # Errors
    ///
    /// Returns the classified failure; a refused redirect target is reported
    /// like a refused initial target.
    async fn fetch(&self, request: FetchRequest) -> Result<FetchResponse, TransportError>;
}

#[async_trait]
impl BinaryTransport for ReqwestTransport {
    async fn fetch(&self, request: FetchRequest) -> Result<FetchResponse, TransportError> {
        let mut uri = request.uri.clone();
        let mut hops = 0usize;
        loop {
            let (status, headers, body, truncated) =
                fetch_hop(self, &uri, request.timeout, request.max_body).await?;
            if (300..=399).contains(&status) && hops < request.max_redirects {
                if let Some(location) = header(&headers, "location") {
                    uri = resolve_location(&uri, location)?;
                    hops += 1;
                    continue;
                }
            }
            return Ok(FetchResponse {
                status,
                headers,
                body,
                truncated,
            });
        }
    }
}

fn header<'a>(headers: &'a [HttpHeader], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// Resolve a `Location` value against the hop that produced it.
fn resolve_location(base: &str, location: &str) -> Result<String, TransportError> {
    let base = Url::parse(base).map_err(|_| TransportError::InvalidUri)?;
    base.join(location.trim())
        .map(|url| url.to_string())
        .map_err(|_| TransportError::InvalidUri)
}

async fn fetch_hop(
    transport: &ReqwestTransport,
    uri: &str,
    timeout: Duration,
    max_body: usize,
) -> Result<(u16, Vec<HttpHeader>, Vec<u8>, bool), TransportError> {
    let url = Url::parse(uri).map_err(|_| TransportError::InvalidUri)?;
    let addresses = transport
        .policy()
        .resolve(&url)
        .await
        .map_err(|blocked| TransportError::Blocked(blocked.hint().to_owned()))?;

    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(timeout);
    if let Some(Host::Domain(domain)) = url.host() {
        if !addresses.is_empty() {
            builder = builder.resolve_to_addrs(domain, &addresses);
        }
    }
    let client = builder
        .build()
        .map_err(|error| TransportError::Other(error.to_string()))?;

    let mut response = client
        .get(url)
        .timeout(timeout)
        .send()
        .await
        .map_err(classify)?;
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_ascii_lowercase(),
                value.to_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();

    let mut body = Vec::new();
    let mut truncated = false;
    loop {
        let Some(chunk) = response.chunk().await.map_err(classify)? else {
            break;
        };
        let room = max_body.saturating_sub(body.len());
        if chunk.len() > room {
            body.extend_from_slice(&chunk[..room]);
            truncated = true;
            break;
        }
        body.extend_from_slice(&chunk);
    }
    Ok((status, headers, body, truncated))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use crate::ssrf::SsrfPolicy;

    use super::*;

    fn policy() -> SsrfPolicy {
        SsrfPolicy::new(BTreeSet::from(["127.0.0.1".to_owned()]), &BTreeSet::new())
    }

    /// Serve `responses` on fresh connections, one response per connection.
    async fn serve(responses: Vec<String>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let handle = tokio::spawn(async move {
            let mut requests = Vec::new();
            for response in responses {
                let (mut socket, _) = listener.accept().await.expect("accept");
                let mut buffer = vec![0_u8; 4096];
                let read = socket.read(&mut buffer).await.expect("read");
                requests.push(String::from_utf8_lossy(&buffer[..read]).into_owned());
                socket.write_all(response.as_bytes()).await.expect("write");
            }
            requests
        });
        (format!("http://{address}"), handle)
    }

    #[tokio::test]
    async fn a_redirect_is_followed_and_the_last_body_is_returned() {
        let (base, server) = serve(vec![
            "HTTP/1.1 302 Found\r\nlocation: /final\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                .to_owned(),
            "HTTP/1.1 200 OK\r\ncontent-type: image/png\r\ncontent-length: 4\r\nconnection: close\r\n\r\npng!"
                .to_owned(),
        ])
        .await;

        let transport = ReqwestTransport::new(policy());
        let response = transport
            .fetch(FetchRequest {
                uri: format!("{base}/start"),
                timeout: Duration::from_secs(5),
                max_redirects: 3,
                max_body: 64,
            })
            .await
            .expect("response");
        assert_eq!(response.status, 200);
        assert_eq!(response.header("content-type"), Some("image/png"));
        assert_eq!(response.body, b"png!");
        assert!(!response.truncated);

        let requests = server.await.expect("server");
        assert_eq!(requests.len(), 2);
        assert!(requests[0].starts_with("GET /start HTTP/1.1"));
        assert!(requests[1].starts_with("GET /final HTTP/1.1"));
    }

    #[tokio::test]
    async fn the_redirect_limit_returns_the_last_3xx() {
        let redirect = || {
            "HTTP/1.1 302 Found\r\nlocation: /again\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                .to_owned()
        };
        let (base, server) = serve(vec![redirect(), redirect(), redirect(), redirect()]).await;

        let transport = ReqwestTransport::new(policy());
        let response = transport
            .fetch(FetchRequest {
                uri: format!("{base}/loop"),
                timeout: Duration::from_secs(5),
                max_redirects: 3,
                max_body: 64,
            })
            .await
            .expect("response");
        assert_eq!(response.status, 302);
        assert_eq!(server.await.expect("server").len(), 4);
    }

    #[tokio::test]
    async fn a_redirect_target_is_validated_again() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let location = format!("http://localhost:{}/final", address.port());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buffer = vec![0_u8; 4096];
            let read = socket.read(&mut buffer).await.expect("read");
            assert!(read > 0, "the client sent no request");
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 302 Found\r\nlocation: {location}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .await
                .expect("write");
        });

        // Only the literal `127.0.0.1` host is allowlisted, so the redirect to
        // `localhost` resolves to a blocked loopback address.
        let transport = ReqwestTransport::new(policy());
        let error = transport
            .fetch(FetchRequest {
                uri: format!("http://{address}/start"),
                timeout: Duration::from_secs(5),
                max_redirects: 3,
                max_body: 64,
            })
            .await
            .expect_err("blocked redirect");
        assert_eq!(
            error,
            TransportError::Blocked("uri target is not allowed".to_owned())
        );
        server.await.expect("server");
    }

    #[tokio::test]
    async fn the_body_is_cut_at_the_limit() {
        let (base, server) = serve(vec![
            "HTTP/1.1 200 OK\r\ncontent-length: 8\r\nconnection: close\r\n\r\n01234567".to_owned(),
        ])
        .await;

        let transport = ReqwestTransport::new(policy());
        let response = transport
            .fetch(FetchRequest {
                uri: base,
                timeout: Duration::from_secs(5),
                max_redirects: 0,
                max_body: 4,
            })
            .await
            .expect("response");
        assert_eq!(response.body, b"0123");
        assert!(response.truncated);
        server.await.expect("server");
    }
}

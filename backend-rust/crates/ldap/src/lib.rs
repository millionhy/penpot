//! Minimal LDAP client for `login-with-ldap`.
//!
//! Ports the parts of `app.auth.ldap` the login command needs: connect
//! (plain, LDAPS or `StartTLS`), bind with the service account, search for
//! the user, bind as that user and return its identity. Filters cover the
//! RFC 4515 subset Penpot's default query uses: `&`, `|`, `!`, `attr=value`
//! and `attr=*`.
//!
//! Not ported: attribute option handling, paged search, referrals and
//! SASL.

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

/// Connection parameters decoded from the `ldap-*` configuration keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LdapConfig {
    pub host: String,
    pub port: u16,
    pub bind_dn: String,
    pub bind_password: String,
    pub base_dn: String,
    pub query: String,
    pub attrs_username: String,
    pub attrs_email: String,
    pub attrs_fullname: String,
    /// Connect with implicit TLS (`ldap-ssl`).
    pub ssl: bool,
    /// Upgrade the plain connection with `StartTLS` (`ldap-starttls`).
    pub starttls: bool,
}

impl Default for LdapConfig {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 389,
            bind_dn: String::new(),
            bind_password: String::new(),
            base_dn: String::new(),
            query: "(|(uid=:username)(mail=:username))".to_owned(),
            attrs_username: "uid".to_owned(),
            attrs_email: "mail".to_owned(),
            attrs_fullname: "cn".to_owned(),
            ssl: false,
            starttls: false,
        }
    }
}

/// The identity the directory vouched for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LdapUser {
    pub fullname: String,
    pub email: String,
}

#[derive(Debug, thiserror::Error)]
pub enum LdapError {
    #[error("unable to connect to ldap server: {0}")]
    Connect(String),
    #[error("invalid ldap response: {0}")]
    Protocol(String),
    #[error("ldap tls failed: {0}")]
    Tls(String),
}

/// Request timeout for one LDAP exchange.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Upper bound on one LDAP message.
const MAX_MESSAGE: usize = 1024 * 1024;

type Stream = Box<dyn StreamTrait>;

trait StreamTrait: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> StreamTrait for T {}

/// One authenticated directory lookup.
#[derive(Debug, Clone)]
pub struct LdapClient {
    config: LdapConfig,
}

impl LdapClient {
    #[must_use]
    pub fn new(config: LdapConfig) -> Self {
        Self { config }
    }

    /// Search for `email` and bind as the found entry with `password`.
    /// `Ok(None)` means the directory rejected the credentials.
    ///
    /// # Errors
    ///
    /// Returns [`LdapError`] when the connection, TLS upgrade or protocol
    /// fails, or when the entry has no usable identity attributes.
    pub async fn authenticate(
        &self,
        email: &str,
        password: &str,
    ) -> Result<Option<LdapUser>, LdapError> {
        let mut conn = self.connect().await?;
        let mut next_id = 1_u32;
        if self.config.starttls {
            conn = self.upgrade_starttls(conn, &mut next_id).await?;
        }
        self.bind(
            &mut conn,
            &mut next_id,
            &self.config.bind_dn,
            &self.config.bind_password,
        )
        .await?;

        let filter = self.filter(email)?;
        let entry = self.search(&mut conn, &mut next_id, &filter).await?;
        let Some(entry) = entry else {
            return Ok(None);
        };
        if !self
            .try_bind(&mut conn, &mut next_id, &entry.dn, password)
            .await?
        {
            return Ok(None);
        }
        let fullname = entry
            .first(&self.config.attrs_fullname)
            .unwrap_or_default()
            .to_owned();
        let email = entry
            .first(&self.config.attrs_email)
            .unwrap_or_default()
            .to_owned();
        if fullname.is_empty() || !email.contains('@') {
            return Err(LdapError::Protocol(
                "the entry has no usable cn or mail attribute".to_owned(),
            ));
        }
        Ok(Some(LdapUser { fullname, email }))
    }

    async fn connect(&self) -> Result<Stream, LdapError> {
        let address = format!("{}:{}", self.config.host, self.config.port);
        let tcp = tokio::time::timeout(TIMEOUT, TcpStream::connect(&address))
            .await
            .map_err(|_| LdapError::Connect("connect timed out".to_owned()))?
            .map_err(|error| LdapError::Connect(error.to_string()))?;
        if self.config.ssl {
            let tls = tls_connector()?;
            let name = server_name(&self.config.host)?;
            let stream = tls
                .connect(name, tcp)
                .await
                .map_err(|error| LdapError::Tls(error.to_string()))?;
            return Ok(Box::new(stream));
        }
        Ok(Box::new(tcp))
    }

    async fn upgrade_starttls(
        &self,
        mut conn: Stream,
        next_id: &mut u32,
    ) -> Result<Stream, LdapError> {
        let id = take_id(next_id);
        let request = extended_request(id, "1.3.6.1.4.1.1466.20037");
        let response = exchange(&mut conn, &request).await?;
        let (tag, body) = parse_message(&response)?;
        if tag != 0x78 {
            return Err(LdapError::Protocol("expected extended response".to_owned()));
        }
        let code = result_code(body)?;
        if code != 0 {
            return Err(LdapError::Protocol(format!(
                "starttls refused with result code {code}"
            )));
        }
        let tls = tls_connector()?;
        let name = server_name(&self.config.host)?;
        let stream = tls
            .connect(name, conn)
            .await
            .map_err(|error| LdapError::Tls(error.to_string()))?;
        Ok(Box::new(stream))
    }

    fn filter(&self, email: &str) -> Result<Vec<u8>, LdapError> {
        let escaped = escape_filter_value(email);
        let query = self.config.query.replace(":username", &escaped);
        parse_filter(query.as_bytes()).map_err(LdapError::Protocol)
    }

    async fn bind(
        &self,
        conn: &mut Stream,
        next_id: &mut u32,
        dn: &str,
        password: &str,
    ) -> Result<(), LdapError> {
        if !self.try_bind(conn, next_id, dn, password).await? {
            return Err(LdapError::Protocol(
                "the service bind was rejected".to_owned(),
            ));
        }
        Ok(())
    }

    async fn try_bind(
        &self,
        conn: &mut Stream,
        next_id: &mut u32,
        dn: &str,
        password: &str,
    ) -> Result<bool, LdapError> {
        let id = take_id(next_id);
        let request = bind_request(id, dn, password);
        let response = exchange(conn, &request).await?;
        let (tag, body) = parse_message(&response)?;
        if tag != 0x61 {
            return Err(LdapError::Protocol("expected bind response".to_owned()));
        }
        Ok(result_code(body)? == 0)
    }

    async fn search(
        &self,
        conn: &mut Stream,
        next_id: &mut u32,
        filter: &[u8],
    ) -> Result<Option<Entry>, LdapError> {
        let id = take_id(next_id);
        let attributes = [
            self.config.attrs_username.as_str(),
            self.config.attrs_email.as_str(),
            self.config.attrs_fullname.as_str(),
        ];
        let request = search_request(id, &self.config.base_dn, filter, &attributes);
        write_message(conn, &request).await?;
        let mut entry = None;
        loop {
            let response = read_message(conn).await?;
            let (tag, body) = parse_message(&response)?;
            match tag {
                0x64 => {
                    if entry.is_none() {
                        entry = Some(parse_entry(body)?);
                    }
                }
                0x65 => {
                    let code = result_code(body)?;
                    if code != 0 {
                        return Err(LdapError::Protocol(format!(
                            "search failed with result code {code}"
                        )));
                    }
                    return Ok(entry);
                }
                _ => return Err(LdapError::Protocol("unexpected search message".to_owned())),
            }
        }
    }
}

fn server_name(host: &str) -> Result<rustls::pki_types::ServerName<'static>, LdapError> {
    rustls::pki_types::ServerName::try_from(host.to_owned())
        .map_err(|error| LdapError::Tls(error.to_string()))
}

fn tls_connector() -> Result<tokio_rustls::TlsConnector, LdapError> {
    let loaded = rustls_native_certs::load_native_certs();
    let mut roots = rustls::RootCertStore::empty();
    for cert in loaded.certs {
        roots
            .add(cert)
            .map_err(|error| LdapError::Tls(error.to_string()))?;
    }
    let config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(tokio_rustls::TlsConnector::from(Arc::new(config)))
}

async fn exchange(conn: &mut Stream, request: &[u8]) -> Result<Vec<u8>, LdapError> {
    write_message(conn, request).await?;
    read_message(conn).await
}

async fn write_message(conn: &mut Stream, request: &[u8]) -> Result<(), LdapError> {
    tokio::time::timeout(TIMEOUT, conn.write_all(request))
        .await
        .map_err(|_| LdapError::Protocol("write timed out".to_owned()))?
        .map_err(|error| LdapError::Connect(error.to_string()))
}

async fn read_message(conn: &mut Stream) -> Result<Vec<u8>, LdapError> {
    let mut header = [0_u8; 2];
    read_exact(conn, &mut header).await?;
    if header[0] != 0x30 {
        return Err(LdapError::Protocol(
            "expected a message sequence".to_owned(),
        ));
    }
    let mut message = header.to_vec();
    match header[1] {
        length @ 0x80..=0xfe => {
            let count = usize::from(length & 0x7f);
            if count == 0 || count > 4 {
                return Err(LdapError::Protocol("bad length prefix".to_owned()));
            }
            let mut bytes = vec![0_u8; count];
            read_exact(conn, &mut bytes).await?;
            let length = bytes
                .iter()
                .fold(0_usize, |acc, byte| (acc << 8) | usize::from(*byte));
            message.extend_from_slice(&bytes);
            read_body(conn, &mut message, length).await?;
        }
        length => read_body(conn, &mut message, usize::from(length)).await?,
    }
    Ok(message)
}

async fn read_body(
    conn: &mut Stream,
    message: &mut Vec<u8>,
    length: usize,
) -> Result<(), LdapError> {
    if length > MAX_MESSAGE {
        return Err(LdapError::Protocol("message is too large".to_owned()));
    }
    let start = message.len();
    message.resize(start + length, 0);
    read_exact(conn, &mut message[start..]).await
}

async fn read_exact(conn: &mut Stream, bytes: &mut [u8]) -> Result<(), LdapError> {
    tokio::time::timeout(TIMEOUT, conn.read_exact(bytes))
        .await
        .map_err(|_| LdapError::Protocol("read timed out".to_owned()))?
        .map_err(|error| LdapError::Connect(error.to_string()))?;
    Ok(())
}

fn take_id(next_id: &mut u32) -> u32 {
    let id = *next_id;
    *next_id += 1;
    id
}

/// Escape one filter value per RFC 4515 §3.
#[must_use]
pub fn escape_filter_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'\\' => out.push_str("\\5c"),
            b'*' => out.push_str("\\2a"),
            b'(' => out.push_str("\\28"),
            b')' => out.push_str("\\29"),
            0 => out.push_str("\\00"),
            byte => out.push(char::from(byte)),
        }
    }
    out
}

// --- BER encoding ---

fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    if body.len() < 0x80 {
        out.push(u8::try_from(body.len()).unwrap_or(0x7f));
    } else {
        let bytes: Vec<u8> = body
            .len()
            .to_be_bytes()
            .into_iter()
            .skip_while(|byte| *byte == 0)
            .collect();
        out.push(0x80 | u8::try_from(bytes.len()).unwrap_or(4));
        out.extend_from_slice(&bytes);
    }
    out.extend_from_slice(body);
    out
}

fn ber_int(value: u32) -> Vec<u8> {
    let mut bytes: Vec<u8> = value
        .to_be_bytes()
        .into_iter()
        .skip_while(|b| *b == 0)
        .collect();
    if bytes.is_empty() {
        bytes.push(0);
    } else if bytes[0] & 0x80 != 0 {
        bytes.insert(0, 0);
    }
    tlv(0x02, &bytes)
}

fn ber_octet(value: &str) -> Vec<u8> {
    tlv(0x04, value.as_bytes())
}

fn message(id: u32, op: Vec<u8>) -> Vec<u8> {
    let mut body = ber_int(id);
    body.extend_from_slice(&op);
    tlv(0x30, &body)
}

fn bind_request(id: u32, dn: &str, password: &str) -> Vec<u8> {
    let mut body = ber_int(3);
    body.extend_from_slice(&ber_octet(dn));
    body.extend_from_slice(&tlv(0x80, password.as_bytes()));
    message(id, tlv(0x60, &body))
}

fn search_request(id: u32, base_dn: &str, filter: &[u8], attributes: &[&str]) -> Vec<u8> {
    let mut body = ber_octet(base_dn);
    body.extend_from_slice(&tlv(0x0a, &[2])); // whole subtree
    body.extend_from_slice(&tlv(0x0a, &[0])); // never dereference
    body.extend_from_slice(&ber_int(1)); // size limit
    body.extend_from_slice(&ber_int(10)); // time limit seconds
    body.extend_from_slice(&tlv(0x01, &[0])); // types only
    body.extend_from_slice(filter);
    let mut list = Vec::new();
    for attribute in attributes {
        list.extend_from_slice(&ber_octet(attribute));
    }
    body.extend_from_slice(&tlv(0x30, &list));
    message(id, tlv(0x63, &body))
}

fn extended_request(id: u32, oid: &str) -> Vec<u8> {
    let mut body = tlv(0x80, oid.as_bytes());
    body = tlv(0x77, &body);
    message(id, body)
}

/// Parse one RFC 4515 filter into a BER filter.
///
/// # Errors
///
/// Returns a message when the filter is malformed or only uses operators
/// outside the supported subset.
pub fn parse_filter(input: &[u8]) -> Result<Vec<u8>, String> {
    let mut parser = FilterParser { input, pos: 0 };
    let filter = parser.filter()?;
    if parser.pos != input.len() {
        return Err("trailing filter characters".to_owned());
    }
    Ok(filter)
}

struct FilterParser<'a> {
    input: &'a [u8],
    pos: usize,
}

impl FilterParser<'_> {
    fn filter(&mut self) -> Result<Vec<u8>, String> {
        self.expect(b'(')?;
        let byte = *self.input.get(self.pos).ok_or("truncated filter")?;
        let encoded = match byte {
            b'&' | b'|' => {
                self.pos += 1;
                let tag = if byte == b'&' { 0xa0 } else { 0xa1 };
                let mut body = Vec::new();
                while self.input.get(self.pos) == Some(&b'(') {
                    body.extend_from_slice(&self.filter()?);
                }
                if body.is_empty() {
                    return Err("empty and/or filter".to_owned());
                }
                tlv(tag, &body)
            }
            b'!' => {
                self.pos += 1;
                let inner = self.filter()?;
                tlv(0xa2, &inner)
            }
            _ => self.attribute()?,
        };
        self.expect(b')')?;
        Ok(encoded)
    }

    fn attribute(&mut self) -> Result<Vec<u8>, String> {
        let start = self.pos;
        while let Some(byte) = self.input.get(self.pos) {
            if *byte == b'=' {
                break;
            }
            if matches!(*byte, b'(' | b')') {
                return Err("attribute has no =".to_owned());
            }
            self.pos += 1;
        }
        let attribute = &self.input[start..self.pos];
        if attribute.is_empty() || self.input.get(self.pos) != Some(&b'=') {
            return Err("malformed filter attribute".to_owned());
        }
        self.pos += 1;
        let mut value = Vec::new();
        while let Some(byte) = self.input.get(self.pos) {
            match *byte {
                b'(' | b')' => break,
                b'\\' => {
                    let hex = self
                        .input
                        .get(self.pos + 1..self.pos + 3)
                        .ok_or("truncated filter escape")?;
                    let text = std::str::from_utf8(hex).map_err(|_| "bad filter escape")?;
                    value.push(u8::from_str_radix(text, 16).map_err(|_| "bad filter escape")?);
                    self.pos += 3;
                }
                byte => {
                    value.push(byte);
                    self.pos += 1;
                }
            }
        }
        let attribute = std::str::from_utf8(attribute).map_err(|_| "bad attribute name")?;
        if value == b"*" {
            return Ok(tlv(0x87, attribute.as_bytes()));
        }
        let mut body = ber_octet(attribute);
        body.extend_from_slice(&tlv(0x04, &value));
        Ok(tlv(0xa3, &body))
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.input.get(self.pos) == Some(&byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("expected `{}`", char::from(byte)))
        }
    }
}

// --- BER decoding ---

fn parse_tlv(input: &[u8]) -> Result<(u8, &[u8], &[u8]), String> {
    let (&tag, rest) = input.split_first().ok_or("empty tlv")?;
    let (&length, rest) = rest.split_first().ok_or("truncated tlv")?;
    let (length, rest) = if length < 0x80 {
        (usize::from(length), rest)
    } else {
        let count = usize::from(length & 0x7f);
        if count == 0 || count > 4 || rest.len() < count {
            return Err("bad tlv length".to_owned());
        }
        let length = rest[..count]
            .iter()
            .fold(0_usize, |acc, byte| (acc << 8) | usize::from(*byte));
        (length, &rest[count..])
    };
    if rest.len() < length {
        return Err("truncated tlv body".to_owned());
    }
    Ok((tag, &rest[..length], &rest[length..]))
}

fn parse_message(input: &[u8]) -> Result<(u8, &[u8]), LdapError> {
    let (tag, body, rest) = parse_tlv(input).map_err(LdapError::Protocol)?;
    if tag != 0x30 || !rest.is_empty() {
        return Err(LdapError::Protocol("bad message envelope".to_owned()));
    }
    let (_, _, rest) = parse_tlv(body).map_err(LdapError::Protocol)?;
    let (tag, op, rest) = parse_tlv(rest).map_err(LdapError::Protocol)?;
    if !rest.is_empty() {
        return Err(LdapError::Protocol("trailing message bytes".to_owned()));
    }
    Ok((tag, op))
}

fn result_code(body: &[u8]) -> Result<u8, LdapError> {
    let (tag, code, _) = parse_tlv(body).map_err(LdapError::Protocol)?;
    if tag != 0x0a && tag != 0x02 {
        return Err(LdapError::Protocol("expected result code".to_owned()));
    }
    Ok(*code.last().unwrap_or(&0xff))
}

#[derive(Debug, Default)]
struct Entry {
    dn: String,
    attributes: Vec<(String, Vec<String>)>,
}

impl Entry {
    fn first(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(attribute, _)| attribute.eq_ignore_ascii_case(name))
            .and_then(|(_, values)| values.first())
            .map(String::as_str)
    }
}

fn parse_entry(body: &[u8]) -> Result<Entry, LdapError> {
    let (tag, dn, rest) = parse_tlv(body).map_err(LdapError::Protocol)?;
    if tag != 0x04 {
        return Err(LdapError::Protocol("entry has no dn".to_owned()));
    }
    let mut entry = Entry {
        dn: String::from_utf8_lossy(dn).into_owned(),
        attributes: Vec::new(),
    };
    let (tag, attributes, _) = parse_tlv(rest).map_err(LdapError::Protocol)?;
    if tag != 0x30 {
        return Err(LdapError::Protocol(
            "entry has no attribute list".to_owned(),
        ));
    }
    let mut rest = attributes;
    while !rest.is_empty() {
        let (tag, attribute, next) = parse_tlv(rest).map_err(LdapError::Protocol)?;
        rest = next;
        if tag != 0x30 {
            return Err(LdapError::Protocol("bad attribute".to_owned()));
        }
        let (tag, name, values) = parse_tlv(attribute).map_err(LdapError::Protocol)?;
        if tag != 0x04 {
            return Err(LdapError::Protocol("bad attribute name".to_owned()));
        }
        let (tag, mut values, _) = parse_tlv(values).map_err(LdapError::Protocol)?;
        if tag != 0x31 {
            return Err(LdapError::Protocol("bad attribute values".to_owned()));
        }
        let mut collected = Vec::new();
        while !values.is_empty() {
            let (tag, value, next) = parse_tlv(values).map_err(LdapError::Protocol)?;
            values = next;
            if tag != 0x04 {
                return Err(LdapError::Protocol("bad attribute value".to_owned()));
            }
            collected.push(String::from_utf8_lossy(value).into_owned());
        }
        entry
            .attributes
            .push((String::from_utf8_lossy(name).into_owned(), collected));
    }
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    fn bind_ok(id: u32) -> Vec<u8> {
        let mut body = tlv(0x0a, &[0]);
        body.extend_from_slice(&tlv(0x04, &[]));
        body.extend_from_slice(&tlv(0x04, &[]));
        message(id, tlv(0x61, &body))
    }

    fn entry(id: u32) -> Vec<u8> {
        let mut attributes = Vec::new();
        for (name, value) in [
            ("uid", "ana"),
            ("mail", "ana@example.com"),
            ("cn", "Ana Example"),
        ] {
            let mut partial = tlv(0x04, name.as_bytes());
            partial.extend_from_slice(&tlv(0x31, &tlv(0x04, value.as_bytes())));
            attributes.extend_from_slice(&tlv(0x30, &partial));
        }
        let mut body = tlv(0x04, b"uid=ana,dc=example,dc=com");
        body.extend_from_slice(&tlv(0x30, &attributes));
        message(id, tlv(0x64, &body))
    }

    fn search_done(id: u32) -> Vec<u8> {
        let mut body = tlv(0x0a, &[0]);
        body.extend_from_slice(&tlv(0x04, &[]));
        body.extend_from_slice(&tlv(0x04, &[]));
        message(id, tlv(0x65, &body))
    }

    fn message_id(input: &[u8]) -> u32 {
        let (_, body, _) = parse_tlv(input).expect("envelope");
        let (_, id, _) = parse_tlv(body).expect("id");
        id.iter()
            .fold(0_u32, |acc, byte| (acc << 8) | u32::from(*byte))
    }

    async fn read_one(stream: &mut Stream) -> Vec<u8> {
        read_message(stream).await.expect("request")
    }

    async fn fake_server(password: &'static str) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr").to_string();
        let handle = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.expect("accept");
            let mut stream: Stream = Box::new(tcp);
            // Service bind.
            let request = read_one(&mut stream).await;
            let reply = bind_ok(message_id(&request));
            write_message(&mut stream, &reply)
                .await
                .expect("bind reply");
            // Search.
            let request = read_one(&mut stream).await;
            let id = message_id(&request);
            write_message(&mut stream, &entry(id)).await.expect("entry");
            write_message(&mut stream, &search_done(id))
                .await
                .expect("done");
            // User bind.
            let request = read_one(&mut stream).await;
            let id = message_id(&request);
            let accepted = request
                .windows(password.len())
                .any(|window| window == password.as_bytes());
            let mut body = tlv(0x0a, &[if accepted { 0 } else { 49 }]);
            body.extend_from_slice(&tlv(0x04, &[]));
            body.extend_from_slice(&tlv(0x04, &[]));
            write_message(&mut stream, &message(id, tlv(0x61, &body)))
                .await
                .expect("user bind reply");
        });
        (address, handle)
    }

    fn config(address: &str) -> LdapConfig {
        let (host, port) = address.rsplit_once(':').expect("host:port");
        LdapConfig {
            host: host.to_owned(),
            port: port.parse().expect("port"),
            bind_dn: "cn=admin,dc=example,dc=com".to_owned(),
            bind_password: "admin".to_owned(),
            base_dn: "dc=example,dc=com".to_owned(),
            ..LdapConfig::default()
        }
    }

    #[tokio::test]
    async fn authenticate_searches_and_binds_the_entry() {
        let (address, server) = fake_server("secret").await;
        let client = LdapClient::new(config(&address));
        let user = client
            .authenticate("ana@example.com", "secret")
            .await
            .expect("auth")
            .expect("user");
        assert_eq!(
            user,
            LdapUser {
                fullname: "Ana Example".to_owned(),
                email: "ana@example.com".to_owned(),
            }
        );
        server.await.expect("server");
    }

    #[tokio::test]
    async fn a_rejected_bind_answers_none() {
        let (address, server) = fake_server("secret").await;
        let client = LdapClient::new(config(&address));
        assert!(client
            .authenticate("ana@example.com", "wrong")
            .await
            .expect("auth")
            .is_none());
        server.await.expect("server");
    }

    #[tokio::test]
    async fn filter_values_are_escaped_and_parsed() {
        assert_eq!(escape_filter_value("a*b(c)"), "a\\2ab\\28c\\29");
        let filter = parse_filter(b"(|(uid=a\\2ab)(mail=a\\2ab))").expect("filter");
        assert_eq!(filter[0], 0xa1);
        // The parser turns `\2a` back into a literal `*` byte, so the
        // equality value is `a*b`, not a presence filter.
        assert!(filter.windows(3).any(|window| window == b"a*b"));
        assert!(parse_filter(b"(uid=ana").is_err());
        assert!(parse_filter(b"()").is_err());
    }

    #[tokio::test]
    async fn an_unreachable_host_is_a_connect_error() {
        let client = LdapClient::new(LdapConfig {
            host: "127.0.0.1".to_owned(),
            port: 1,
            ..LdapConfig::default()
        });
        assert!(matches!(
            client.authenticate("a@b.c", "x").await,
            Err(LdapError::Connect(_))
        ));
    }
}

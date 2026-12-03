//! axum router and the RPC dispatch pipeline.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Instant;

use axum::extract::connect_info::ConnectInfo;
use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::Router;
use errors::Cause;
use tracing::Instrument as _;
use transit::Value;
use uuid::Uuid;

use crate::audit_middleware::AuditRecorder;
use crate::climit::ConcurrencyLimiter;
use crate::context::{CommandContext, Identity, Module};
use crate::params::{merge_params, parse_query, ValidationError};
use crate::registry::{authorize, HandlerFuture, Registry};
use crate::response::{encode, CommandResult};
use crate::webhook_events::{self, WebhookEvents};

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// `x-shared-key: <key-id> <key>` entries (`::setup/shared-keys`).
pub type SharedKeys = BTreeMap<String, String>;

/// Resolves the caller identity from request headers.
///
/// The lookup is async because the live implementation reads
/// `http_session_v2` / `access_token` through sqlx.
#[async_trait::async_trait]
pub trait SessionResolver: Send + Sync {
    /// # Errors
    ///
    /// A controlled error when the presented credential is malformed.
    async fn resolve(
        &self,
        headers: &HeaderMap,
        session_id: Option<Uuid>,
    ) -> Result<Identity, Cause>;
}

/// The default resolver: no sessions, no tokens.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoSessions;

#[async_trait::async_trait]
impl SessionResolver for NoSessions {
    async fn resolve(
        &self,
        _headers: &HeaderMap,
        _session_id: Option<Uuid>,
    ) -> Result<Identity, Cause> {
        Ok(Identity::default())
    }
}

/// Wraps commands marked `::db/transaction`.
pub trait TransactionHook: Send + Sync {
    fn wrap(&self, ctx: CommandContext, next: HandlerFuture) -> HandlerFuture;
}

/// The M3 placeholder: runs the command without a database transaction.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoTransactions;

impl TransactionHook for NoTransactions {
    fn wrap(&self, _ctx: CommandContext, next: HandlerFuture) -> HandlerFuture {
        next
    }
}

/// Behaviour switches that come from config flags.
#[derive(Debug, Clone)]
pub struct Options {
    /// `client-header-check-middleware`: require `x-client`.
    pub client_header_check: bool,
    /// `transit-readable-response`: always use verbose transit.
    pub transit_readable: bool,
    /// Request body limit; over it the router answers
    /// `:validation/:request-body-too-large` (413).
    pub max_body_bytes: usize,
    /// `allowed-origins`. An empty list disables CORS, matching `mw/cors`'
    /// fail-closed branch when the flag is on but no origin is configured.
    pub cors_allowed_origins: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            client_header_check: false,
            transit_readable: false,
            max_body_bytes: 16 * 1024 * 1024,
            cors_allowed_origins: Vec::new(),
        }
    }
}

/// Shared state of the router.
#[derive(Clone)]
pub struct AppState {
    pub registry: Arc<Registry>,
    pub resolver: Arc<dyn SessionResolver>,
    pub transactions: Arc<dyn TransactionHook>,
    /// `app.rpc.climit`: `None` leaves the stage a no-op.
    pub climiter: Option<Arc<ConcurrencyLimiter>>,
    /// `app.rpc.rlimit`: `None` leaves the stage a no-op.
    pub rate_limiter: Option<Arc<crate::rlimit::RateLimiter>>,
    /// `mw/wrap-audit`: `None` leaves the stage a no-op.
    pub audit: Option<Arc<AuditRecorder>>,
    /// `::webhooks/event?`: `None` leaves the stage a no-op.
    pub webhooks: Option<Arc<dyn WebhookEvents>>,
    pub shared_keys: SharedKeys,
    pub public_uri: String,
    pub options: Options,
}

impl AppState {
    #[must_use]
    pub fn new(registry: Registry) -> Self {
        Self {
            registry: Arc::new(registry),
            resolver: Arc::new(NoSessions),
            transactions: Arc::new(NoTransactions),
            climiter: None,
            rate_limiter: None,
            audit: None,
            webhooks: None,
            shared_keys: SharedKeys::new(),
            public_uri: "http://localhost:3449".to_owned(),
            options: Options::default(),
        }
    }

    #[must_use]
    pub fn with_resolver(mut self, resolver: Arc<dyn SessionResolver>) -> Self {
        self.resolver = resolver;
        self
    }

    #[must_use]
    pub fn with_transactions(mut self, transactions: Arc<dyn TransactionHook>) -> Self {
        self.transactions = transactions;
        self
    }

    #[must_use]
    pub fn with_climiter(mut self, climiter: Arc<ConcurrencyLimiter>) -> Self {
        self.climiter = Some(climiter);
        self
    }

    #[must_use]
    pub fn with_rate_limiter(mut self, limiter: Arc<crate::rlimit::RateLimiter>) -> Self {
        self.rate_limiter = Some(limiter);
        self
    }

    #[must_use]
    pub fn with_audit(mut self, audit: Arc<AuditRecorder>) -> Self {
        self.audit = Some(audit);
        self
    }

    #[must_use]
    pub fn with_webhooks(mut self, webhooks: Arc<dyn WebhookEvents>) -> Self {
        self.webhooks = Some(webhooks);
        self
    }

    #[must_use]
    pub fn with_shared_key(mut self, id: impl Into<String>, key: impl Into<String>) -> Self {
        self.shared_keys.insert(id.into(), key.into());
        self
    }

    #[must_use]
    pub fn with_public_uri(mut self, uri: impl Into<String>) -> Self {
        self.public_uri = uri.into();
        self
    }

    #[must_use]
    pub fn with_options(mut self, options: Options) -> Self {
        self.options = options;
        self
    }
}

/// Build the three RPC routes plus the doc redirects.
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/api/main/methods/{name}", any(dispatch_main))
        .route("/api/rpc/command/{name}", any(dispatch_main))
        .route("/api/management/methods/{name}", any(dispatch_management))
        .route("/api/_doc", get(redirect_doc))
        .route("/api/doc", get(redirect_doc))
        .route("/api/openapi", get(redirect_openapi))
        .route("/api/openapi.join", get(redirect_openapi_json))
        .with_state(state)
}

async fn dispatch_main(
    State(state): State<AppState>,
    Path(name): Path<String>,
    request: Request,
) -> Response {
    dispatch(state, Module::Main, name, request).await
}

async fn dispatch_management(
    State(state): State<AppState>,
    Path(name): Path<String>,
    request: Request,
) -> Response {
    dispatch(state, Module::Management, name, request).await
}

async fn dispatch(state: AppState, module: Module, name: String, request: Request) -> Response {
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let allowed_origins = state.options.cors_allowed_origins.clone();
    let cors = module == Module::Main && !allowed_origins.is_empty();

    let response = if cors && request.method() == Method::OPTIONS {
        StatusCode::NO_CONTENT.into_response()
    } else {
        dispatch_inner(state, module, name, request).await
    };

    if cors {
        apply_cors(response, origin, &allowed_origins)
    } else {
        response
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one linear pass over the wrapper stages keeps the order visible"
)]
async fn dispatch_inner(
    state: AppState,
    module: Module,
    name: String,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let method = parts.method.clone();
    let is_read = method == Method::GET || method == Method::HEAD;

    // Route middleware: CSRF header check (main) and shared key (management).
    if module == Module::Main
        && state.options.client_header_check
        && parts.headers.get("x-client").is_none()
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let auth_key_id = if module == Module::Management {
        match check_shared_key(&parts.headers, &state.shared_keys) {
            Some(id) => Some(id),
            None => return StatusCode::FORBIDDEN.into_response(),
        }
    } else {
        None
    };

    // `rpc.clj` raises this before it resolves the handler, so GET of an
    // unknown non-`get-` name is a 405, not a 404.
    if is_read && !name.starts_with("get-") {
        return error_response(method_not_allowed());
    }

    let Some(command) = state.registry.get(&name) else {
        return error_response(not_found());
    };

    // Stage: authentication.
    let session_id = header_uuid(&parts.headers, "x-session-id");
    let identity = match state.resolver.resolve(&parts.headers, session_id).await {
        Ok(mut identity) => {
            identity.auth_key_id = auth_key_id;
            identity
        }
        Err(cause) => return error_response(cause),
    };
    if let Err(cause) = authorize(&command.auth, &identity) {
        return error_response(cause);
    }

    // Stage: params-validation.
    let query = parse_query(parts.uri.query().unwrap_or_default());
    let raw = if is_read {
        query.clone()
    } else {
        let content_type = parts
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok());
        match read_params(body, content_type, state.options.max_body_bytes).await {
            Ok(body) => merge_params(&query, &body),
            Err(BodyError::TooLarge) => return error_response(request_body_too_large()),
            Err(BodyError::Invalid(error)) => return error_response(validation(error)),
        }
    };
    let params = match &command.params {
        Some(schema) => match schema.validate(&raw) {
            Ok(params) => params,
            Err(error) => return error_response(validation(error)),
        },
        None => raw,
    };

    // Stage: nitrate-sso is still a no-op; metrics is the span below, rlimit
    // runs when `AppState::rate_limiter` is set, climit runs when
    // `AppState::climiter` is set, and retry / cond stay no-ops until their
    // modules exist.

    let request_id = Uuid::new_v4();
    let verbose = state.options.transit_readable || query_has_transit_verbose(parts.uri.query());
    let ctx = CommandContext {
        name: name.clone(),
        module,
        method: method.clone(),
        path: parts.uri.path().to_owned(),
        request_id,
        session_id,
        client_ip: client_ip(&parts.headers, peer_ip(&parts)),
        params,
        identity,
        headers: parts.headers,
    };

    let profile_id = ctx.profile_id();

    // Stage: rlimit. The reference keys every limit by the profile id and
    // falls back to the client address when the request has no session.
    let mut rate_headers: Vec<(&'static str, String)> = Vec::new();
    if let Some(limiter) = &state.rate_limiter {
        let subject = profile_id.map_or_else(
            || {
                ctx.client_ip
                    .clone()
                    .unwrap_or_else(|| Uuid::nil().to_string())
            },
            |id| id.to_string(),
        );
        if let Some(outcome) = limiter
            .check(ctx.module.as_str(), &command.name, &subject)
            .await
        {
            rate_headers = outcome
                .headers()
                .iter()
                .map(|(name, value)| (*name, (*value).to_owned()))
                .collect();
            if let crate::rlimit::RateCheck::Blocked { retry_after } = outcome.check {
                let response = error_response(crate::rlimit::blocked_cause(retry_after));
                return with_headers(response, &rate_headers);
            }
        }
    }

    // Stage: db-transaction (placeholder).
    let future = (command.handler)(ctx.clone());
    let future = if command.transaction {
        state.transactions.wrap(ctx.clone(), future)
    } else {
        future
    };

    // Stage: metrics (a tracing span plus a completion event). The span sits
    // outside climit so it also covers the time spent in the queue.
    let span = tracing::info_span!(
        "rpc",
        command = %name,
        module = module.as_str(),
        request_id = %request_id
    );
    let started = Instant::now();
    let result = async {
        match &state.climiter {
            Some(limiter) => limiter.scope(&command.climits, profile_id, future).await,
            None => future.await,
        }
    }
    .instrument(span)
    .await;
    tracing::debug!(
        command = %name,
        elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        ok = result.is_ok(),
        "rpc finished"
    );
    if result.is_ok() && command.audit {
        if let Some(audit) = &state.audit {
            let props = result.as_ref().ok().and_then(CommandResult::props);
            let replace_props = result.as_ref().ok().and_then(CommandResult::replace_props);
            let actor = result.as_ref().ok().and_then(CommandResult::actor);
            let audit_name = result.as_ref().ok().and_then(CommandResult::audit_name);
            let audit_context = result.as_ref().ok().and_then(CommandResult::audit_context);
            if let Err(error) = audit
                .record(&ctx, props, replace_props, actor, audit_name, audit_context)
                .await
            {
                tracing::warn!(command = %name, ?error, "audit event could not be stored");
            }
        }
    }
    if result.is_ok() && command.webhook {
        if let Some(webhooks) = &state.webhooks {
            let props = result.as_ref().ok().and_then(CommandResult::props);
            let replace_props = result.as_ref().ok().and_then(CommandResult::replace_props);
            let actor = result.as_ref().ok().and_then(CommandResult::actor);
            let event_name = result
                .as_ref()
                .ok()
                .and_then(CommandResult::audit_name)
                .unwrap_or(&command.name);
            let payload = webhook_events::event_payload(
                now_ms(),
                event_name,
                &ctx,
                props,
                replace_props,
                actor,
            );
            let (label, delay_ms, dedupe) = webhook_batch(&command.name, &ctx);
            if let Err(error) = webhooks.submit(payload, label, delay_ms, dedupe).await {
                tracing::warn!(command = %name, ?error, "webhook event could not be queued");
            }
        }
    }

    let response = match result {
        Ok(mut result) => {
            for (name, value) in &rate_headers {
                result = result.with_header(*name, value.clone());
            }
            encode(&result, verbose)
        }
        Err(cause) => error_response(cause),
    };
    if method == Method::HEAD {
        let (parts, _) = response.into_parts();
        return Response::from_parts(parts, axum::body::Body::empty());
    }
    response
}

/// `::webhooks/batch-key`/`batch-timeout`: only `update-project-pin`
/// batches in the reference; every other command queues one event.
fn webhook_batch(name: &str, ctx: &CommandContext) -> (String, i64, bool) {
    if name != "update-project-pin" {
        return (format!("rpc:{name}"), 0, false);
    }
    let profile = ctx.profile_id().unwrap_or_else(Uuid::nil);
    let project = ctx
        .params
        .get_kw("id")
        .and_then(Value::as_uuid)
        .unwrap_or_else(Uuid::nil);
    (
        format!("rpc:update-project-pin:{profile}:{project}"),
        webhook_events::UPDATE_PROJECT_PIN_BATCH_MS,
        true,
    )
}

/// `mw/wrap-cors`: every response varies by `Origin`; the permissive headers
/// appear only for an origin on the allowlist.
fn apply_cors(mut response: Response, origin: Option<String>, allowed: &[String]) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::VARY, axum::http::HeaderValue::from_static("Origin"));

    let Some(origin) = origin.filter(|origin| allowed.iter().any(|item| item == origin)) else {
        return response;
    };
    let Ok(origin) = axum::http::HeaderValue::from_str(&origin) else {
        return response;
    };
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
        axum::http::HeaderValue::from_static("true"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        axum::http::HeaderValue::from_static("GET,POST,DELETE,OPTIONS,PUT,HEAD,PATCH"),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        axum::http::HeaderValue::from_static(
            "content-type, retry-after, x-rate-limit-remaining, x-rate-limit-reset",
        ),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        axum::http::HeaderValue::from_static("x-frontend-version, x-client, content-type, accept"),
    );
    response
}

enum BodyError {
    TooLarge,
    Invalid(ValidationError),
}

async fn read_params(
    body: axum::body::Body,
    content_type: Option<&str>,
    limit: usize,
) -> Result<Value, BodyError> {
    let Ok(bytes) = axum::body::to_bytes(body, limit).await else {
        return Err(BodyError::TooLarge);
    };
    if bytes.is_empty() {
        return Ok(Value::map([]));
    }
    let is_transit = content_type.is_some_and(|value| {
        value
            .trim()
            .to_ascii_lowercase()
            .starts_with("application/transit+json")
    });
    if is_transit {
        return decode_transit_params(&bytes);
    }
    let is_multipart = content_type.is_some_and(|value| {
        value
            .trim()
            .to_ascii_lowercase()
            .starts_with("multipart/form-data")
    });
    if is_multipart {
        return parse_multipart(&bytes, content_type.unwrap_or_default());
    }
    Err(BodyError::Invalid(ValidationError::new(
        "request body must be application/transit+json or multipart/form-data",
    )))
}

fn decode_transit_params(bytes: &[u8]) -> Result<Value, BodyError> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Err(BodyError::Invalid(ValidationError::new(
            "request body is not UTF-8",
        )));
    };
    match transit::decode(text) {
        Ok(value) if value.is_map() => Ok(value),
        Ok(_) => Err(BodyError::Invalid(ValidationError::new(
            "request body must be a transit map",
        ))),
        Err(error) => Err(BodyError::Invalid(ValidationError::new(format!(
            "malformed transit request body: {error}"
        )))),
    }
}

/// Parse a `multipart/form-data` body into RPC params.
///
/// Text fields stay strings (the schema coerces them, like query values).
/// File parts become `{filename,size,mtype,path}` maps; `path` holds the raw
/// bytes because this backend keeps uploads in memory instead of temp files.
fn parse_multipart(bytes: &[u8], content_type: &str) -> Result<Value, BodyError> {
    let boundary = multipart_boundary(content_type)
        .ok_or_else(|| multipart_error("missing boundary in content-type"))?;
    let delimiter = format!("--{boundary}");
    let terminator = format!("\r\n--{boundary}");
    let mut params = transit::Map::new();
    let mut rest = bytes;
    loop {
        let start = find_bytes(rest, delimiter.as_bytes())
            .ok_or_else(|| multipart_error("missing part delimiter"))?;
        rest = &rest[start + delimiter.len()..];
        if rest.starts_with(b"--") {
            return Ok(Value::Map(params));
        }
        rest = rest
            .strip_prefix(b"\r\n".as_slice())
            .or_else(|| rest.strip_prefix(b"\n".as_slice()))
            .ok_or_else(|| multipart_error("delimiter is not followed by a line break"))?;
        let header_end = find_bytes(rest, b"\r\n\r\n")
            .ok_or_else(|| multipart_error("part headers are not terminated"))?;
        let (headers, after_headers) = (&rest[..header_end], &rest[header_end + 4..]);
        let body_end = find_bytes(after_headers, terminator.as_bytes())
            .ok_or_else(|| multipart_error("part body is not terminated"))?;
        parse_part(headers, &after_headers[..body_end], &mut params)?;
        rest = &after_headers[body_end + 2..];
    }
}

fn multipart_boundary(content_type: &str) -> Option<String> {
    content_type
        .split(';')
        .skip(1)
        .find_map(|item| {
            let (name, value) = item.trim().split_once('=')?;
            name.trim()
                .eq_ignore_ascii_case("boundary")
                .then(|| value.trim().trim_matches('"').to_owned())
        })
        .filter(|boundary| !boundary.is_empty())
}

fn parse_part(headers: &[u8], content: &[u8], params: &mut transit::Map) -> Result<(), BodyError> {
    let Ok(text) = std::str::from_utf8(headers) else {
        return Err(multipart_error("part headers are not UTF-8"));
    };
    let mut disposition = None;
    let mut mtype = None;
    for line in text.split("\r\n").flat_map(|line| line.split('\n')) {
        if line.trim().is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(multipart_error("part header without a colon"));
        };
        match name.trim().to_ascii_lowercase().as_str() {
            "content-disposition" => disposition = Some(value.trim().to_owned()),
            "content-type" => mtype = Some(value.trim().to_owned()),
            _ => {}
        }
    }
    let disposition =
        disposition.ok_or_else(|| multipart_error("part without content-disposition"))?;
    let name = header_param(&disposition, "name")
        .ok_or_else(|| multipart_error("part without a form field name"))?;
    if let Some(filename) = header_param(&disposition, "filename") {
        let size =
            i64::try_from(content.len()).map_err(|_| multipart_error("file part is too large"))?;
        let media = Value::map([
            (Value::kw("filename"), Value::str(filename)),
            (Value::kw("size"), Value::Integer(size)),
            (
                Value::kw("mtype"),
                Value::str(mtype.unwrap_or_else(|| "application/octet-stream".to_owned())),
            ),
            (Value::kw("path"), Value::Binary(content.to_vec())),
        ]);
        params.insert(Value::str(name), media);
    } else {
        let Ok(value) = std::str::from_utf8(content) else {
            return Err(multipart_error("form field is not UTF-8"));
        };
        params.insert(Value::str(name), Value::str(value));
    }
    Ok(())
}

/// Read one `; key=value` pair from a `Content-Disposition` value. Quoted
/// values that contain a semicolon are not supported.
fn header_param(value: &str, key: &str) -> Option<String> {
    value.split(';').skip(1).find_map(|item| {
        let (name, raw) = item.trim().split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case(key)
            .then(|| raw.trim().trim_matches('"').to_owned())
    })
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn multipart_error(message: &str) -> BodyError {
    BodyError::Invalid(ValidationError::new(format!(
        "malformed multipart request body: {message}"
    )))
}

fn check_shared_key(headers: &HeaderMap, keys: &SharedKeys) -> Option<String> {
    let value = headers.get("x-shared-key")?.to_str().ok()?.trim();
    let (id, key) = value.split_once(char::is_whitespace)?;
    let id = id.to_ascii_lowercase();
    let expected = keys.get(&id)?;
    constant_time_eq(key.trim().as_bytes(), expected.as_bytes()).then_some(id)
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

fn header_uuid(headers: &HeaderMap, name: &str) -> Option<Uuid> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value.trim()).ok())
}

/// `inet/parse-request`: `x-real-ip`, then the first `x-forwarded-for` hop,
/// then the socket peer. Values that are not IP literals are skipped.
fn client_ip(headers: &HeaderMap, peer: Option<IpAddr>) -> Option<String> {
    header_str(headers, "x-real-ip")
        .and_then(normalize_ip)
        .or_else(|| {
            header_str(headers, "x-forwarded-for")
                .and_then(|value| value.split(',').next())
                .and_then(normalize_ip)
        })
        .or_else(|| peer.map(|ip| ip.to_string()))
}

fn peer_ip(parts: &axum::http::request::Parts) -> Option<IpAddr> {
    parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip())
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

fn normalize_ip(text: &str) -> Option<String> {
    let text = text.trim();
    let text = text
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(text);
    text.parse::<IpAddr>().ok().map(|ip| ip.to_string())
}

fn query_has_transit_verbose(query: Option<&str>) -> bool {
    query.is_some_and(|query| {
        url::form_urlencoded::parse(query.as_bytes()).any(|(key, _)| key == "transit_verbose")
    })
}

fn error_response(cause: Cause) -> Response {
    errors::handle(&cause).into_response()
}

fn with_headers(mut response: Response, headers: &[(&'static str, String)]) -> Response {
    for (name, value) in headers {
        let (Ok(name), Ok(value)) = (name.parse::<HeaderName>(), HeaderValue::from_str(value))
        else {
            continue;
        };
        response.headers_mut().insert(name, value);
    }
    response
}

fn not_found() -> Cause {
    Cause::error(Value::map([(Value::kw("type"), Value::kw("not-found"))]))
}

fn method_not_allowed() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("restriction")),
        (Value::kw("code"), Value::kw("method-not-allowed")),
        (
            Value::kw("hint"),
            Value::str("method not allowed for this request"),
        ),
    ]))
}

fn validation(error: ValidationError) -> Cause {
    tracing::debug!(%error, "request validation failed");
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("params-validation")),
    ]))
}

fn request_body_too_large() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("request-body-too-large")),
    ]))
}

async fn redirect_doc(State(state): State<AppState>) -> Response {
    redirect(&state, "/api/main/doc")
}

async fn redirect_openapi(State(state): State<AppState>) -> Response {
    redirect(&state, "/api/main/doc/openapi")
}

async fn redirect_openapi_json(State(state): State<AppState>) -> Response {
    redirect(&state, "/api/main/doc/openapi.json")
}

fn redirect(state: &AppState, path: &str) -> Response {
    let base = state.public_uri.trim_end_matches('/');
    let location = format!("{base}{path}");
    let mut response = StatusCode::PERMANENT_REDIRECT.into_response();
    if let Ok(value) = axum::http::HeaderValue::from_str(&location) {
        response.headers_mut().insert(header::LOCATION, value);
    }
    response
}

/// Echo the useful request context. Used by the local binary and the tests.
#[must_use]
pub fn context_snapshot(ctx: &CommandContext) -> CommandResult {
    let mut body = transit::Map::new();
    body.insert(Value::kw("name"), Value::str(ctx.name.clone()));
    body.insert(Value::kw("module"), Value::kw(ctx.module.as_str()));
    body.insert(Value::kw("method"), Value::str(ctx.method.as_str()));
    body.insert(Value::kw("path"), Value::str(ctx.path.clone()));
    body.insert(
        Value::kw("request-id"),
        Value::str(ctx.request_id.to_string()),
    );
    if let Some(session_id) = ctx.session_id {
        body.insert(Value::kw("session-id"), Value::str(session_id.to_string()));
    }
    if let Some(ip) = &ctx.client_ip {
        body.insert(Value::kw("client-ip"), Value::str(ip.clone()));
    }
    if let Some(profile_id) = ctx.profile_id() {
        body.insert(Value::kw("profile-id"), Value::str(profile_id.to_string()));
    }
    body.insert(Value::kw("params"), ctx.params.clone());
    CommandResult::ok(Value::Map(body))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use axum::body::Body;
    use tower::ServiceExt;

    use super::*;
    use crate::climit::{ClimitLimit, ConcurrencyLimiter, LimitTable};
    use crate::registry::Command;

    /// Return a router whose only command holds one `test/global` permit until
    /// the caller drops the request future.
    fn held_router(entered: Arc<AtomicBool>) -> Router {
        let mut registry = Registry::new();
        registry.register(
            Command::new("get-hold", move |_| {
                let entered = Arc::clone(&entered);
                Box::pin(async move {
                    entered.store(true, Ordering::SeqCst);
                    std::future::pending::<()>().await;
                    Ok::<_, Cause>(CommandResult::empty())
                })
            })
            .public()
            .climits([ClimitLimit::global("test/global")]),
        );
        let table = LimitTable::parse("{:test/global {:permits 1 :queue 0}}").expect("table");
        build_router(
            AppState::new(registry).with_climiter(Arc::new(ConcurrencyLimiter::new(table))),
        )
    }

    fn held_request() -> Request<Body> {
        Request::get("/api/main/methods/get-hold")
            .body(Body::empty())
            .expect("request")
    }

    #[tokio::test]
    async fn a_full_bucket_answers_429() {
        let entered = Arc::new(AtomicBool::new(false));
        let app = held_router(Arc::clone(&entered));
        let holder = tokio::spawn({
            let app = app.clone();
            async move { app.oneshot(held_request()).await }
        });

        for _ in 0..1_000 {
            if entered.load(Ordering::SeqCst) {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(entered.load(Ordering::SeqCst), "handler did not start");

        let response = app.clone().oneshot(held_request()).await.expect("response");
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);

        holder.abort();
    }

    #[tokio::test]
    async fn without_a_limiter_every_request_runs() {
        let mut registry = Registry::new();
        registry.register(
            Command::new("get-echo", |ctx| {
                Box::pin(async move { Ok::<_, Cause>(context_snapshot(&ctx)) })
            })
            .public()
            .climits([ClimitLimit::global("test/global")]),
        );
        let app = build_router(AppState::new(registry));
        let response = app.oneshot(held_request_echo()).await.expect("response");
        assert_eq!(response.status(), StatusCode::OK);
    }

    fn held_request_echo() -> Request<Body> {
        Request::get("/api/main/methods/get-echo")
            .body(Body::empty())
            .expect("request")
    }

    #[tokio::test]
    async fn a_rate_limited_command_answers_429() {
        let mut registry = Registry::new();
        registry.register(
            Command::new("get-rate", |ctx| {
                Box::pin(async move { Ok::<_, Cause>(context_snapshot(&ctx)) })
            })
            .public(),
        );
        let table = crate::rlimit::LimitTable::parse("{:default [[:default :window \"1/m\"]]}")
            .expect("table");
        let app = build_router(
            AppState::new(registry)
                .with_rate_limiter(Arc::new(crate::rlimit::RateLimiter::new(table))),
        );

        let first = app.clone().oneshot(rate_request()).await.expect("response");
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(
            first.headers().get("x-rate-limit-remaining").unwrap(),
            "default=0"
        );
        assert!(first.headers().contains_key("x-rate-limit-reset"));

        let second = app.oneshot(rate_request()).await.expect("response");
        assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(second.headers().contains_key("retry-after"));
        assert_eq!(
            second.headers().get("x-rate-limit-remaining").unwrap(),
            "default=0"
        );
    }

    fn rate_request() -> Request<Body> {
        Request::get("/api/main/methods/get-rate")
            .body(Body::empty())
            .expect("request")
    }
}

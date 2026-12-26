use core::fmt::{Debug, Display};

use edge_http::{
    Method,
    io::{
        Error,
        server::{Connection, Handler},
    },
};
use edge_nal::TcpSplit;
use embedded_io_async::{Read, Write};

use log::{debug, error, warn};

use crate::{
    filemanager::{FileTable, get_mime},
    router::{ApiRouterBuilder, RouteSource},
};

pub(crate) struct HttpHandler<S, R, const B: usize = 1024>
where
    R: RouteSource<S>,
{
    config: crate::Config,
    api_router: ApiRouterBuilder<S, R>,
    file_table: FileTable,
}

impl<S, R: RouteSource<S>> HttpHandler<S, R> {
    pub(crate) fn new(
        config: crate::Config,
        api_router: ApiRouterBuilder<S, R>,
        file_table: FileTable,
    ) -> Self {
        // todo: conflit validation
        Self {
            config,
            api_router,
            file_table,
        }
    }
}

impl<S, R: RouteSource<S>, const B: usize> Handler for HttpHandler<S, R, B> {
    type Error<E: Debug> = Error<E>;

    async fn handle<T, const N: usize>(
        &self,
        _task_id: impl Display + Copy,
        conn: &mut Connection<'_, T, N>,
    ) -> Result<(), Self::Error<T::Error>>
    where
        T: Read + Write + TcpSplit,
    {
        let headers = conn.headers()?;
        let method = headers.method;
        let (path, params) = split_target(headers.path);
        debug!(
            "Incoming request: {} {} path={} params={}",
            method, path, path, params.raw
        );

        debug!("Routing to file handler");
        if handle_file_request(self, conn).await? {
            return Ok(());
        }

        debug!("Filehandler got no results. Routing to API handler");
        if handle_api_request(self, conn).await? {
            return Ok(());
        }

        debug!("API handler got no results. Routing to fallback");
        handle_not_found(self, conn).await
    }
}

async fn handle_file_request<T, S, R, const N: usize, const B: usize>(
    handler: &HttpHandler<S, R, B>,
    conn: &mut Connection<'_, T, N>,
) -> Result<bool, Error<T::Error>>
where
    T: Read + Write + TcpSplit,
    R: RouteSource<S>,
{
    let headers = conn.headers()?;

    if headers.method != edge_http::Method::Get {
        return Ok(false);
    }

    let (path, _params) = split_target(headers.path);
    let file = path.strip_prefix('/').unwrap_or(path);
    debug!("Looking up static file: {}", file);

    let page_data = match handler.file_table.get_path(file) {
        Some(data) => data,
        None => return Ok(false),
    };

    let mime: &str = if path.ends_with("/") {
        get_mime(extension("index.html"))
    } else {
        get_mime(extension(path))
    };
    debug!(
        "Serving static file: {} ({} bytes, MIME: {})",
        file,
        page_data.len(),
        mime
    );

    conn.initiate_response(200, Some("OK"), &[("Content-Type", mime)])
        .await?;
    conn.write_all(page_data).await?;

    Ok(true)
}

async fn handle_not_found<T, S, R, const N: usize, const B: usize>(
    handler: &HttpHandler<S, R, B>,
    conn: &mut Connection<'_, T, N>,
) -> Result<(), Error<T::Error>>
where
    T: Read + Write + TcpSplit,
    R: RouteSource<S>,
{
    let routing_rule = {
        let headers = match conn.headers() {
            Ok(h) => h,
            Err(e) => {
                warn!("Failed to get fallback path: {:?}", e);
                conn.initiate_response(404, Some("Not Found"), &[]).await?;
                return Ok(());
            }
        };

        let (path, _) = split_target(headers.path);

        crate::rules::get_match_rule(path, handler.config.rules)
    };

    let Some(crate::rules::RuleType::Fallback(fallback_type)) = routing_rule else {
        conn.initiate_response(404, Some("Not Found"), &[]).await?;
        return Ok(());
    };

    let server_path = match fallback_type {
        crate::rules::FallbackType::Redirect(p) => {
            conn.initiate_response(302, Some("Found"), &[("Location", p)])
                .await?;
            return Ok(());
        }
        crate::rules::FallbackType::Serve(p) => p,
    };

    let serve_file = server_path.strip_prefix('/').unwrap_or(server_path);

    let page_data = match handler.file_table.get_path(serve_file) {
        Some(data) => data,
        None => {
            conn.initiate_response(404, Some("Not Found"), &[]).await?;
            return Ok(());
        }
    };

    let mime: &str = if server_path.ends_with("/") {
        get_mime(extension("index.html"))
    } else {
        get_mime(extension(server_path))
    };
    debug!(
        "Serving static file: {} ({} bytes, MIME: {})",
        serve_file,
        page_data.len(),
        mime
    );

    conn.initiate_response(200, Some("OK"), &[("Content-Type", mime)])
        .await?;
    conn.write_all(page_data).await?;

    Ok(())
}

async fn handle_api_request<T, S, R, const N: usize, const B: usize>(
    handler: &HttpHandler<S, R, B>,
    conn: &mut Connection<'_, T, N>,
) -> Result<bool, Error<T::Error>>
where
    T: Read + Write + TcpSplit,
    R: RouteSource<S>,
{
    let content_length = conn.headers()?.headers.content_len().unwrap_or(0) as usize;

    if content_length > B {
        error!(
            "API request rejected: body too large ({} > {} bytes)",
            content_length, B
        );
        conn.initiate_response(500, Some("BODY_TOO_BIG"), &[])
            .await?;
        return Ok(true);
    }

    // Read the whole body; a single read may return a partial chunk.
    let mut buf = [0u8; B];
    let mut filled = 0;
    while filled < content_length {
        match conn.read(&mut buf[filled..content_length]).await {
            Ok(0) => break,
            Ok(n) => {
                debug!("Read {} bytes of body ({} total)", n, filled + n);
                filled += n;
            }
            Err(_) => {
                error!("Failed to read request body");
                conn.initiate_response(400, Some("Failed to parse body"), &[])
                    .await?;
                return Ok(true);
            }
        }
    }

    if filled != content_length {
        error!(
            "Incomplete body read: {} / {} bytes",
            filled, content_length
        );
        conn.initiate_response(400, Some("Failed to parse body"), &[])
            .await?;
        return Ok(true);
    }

    let headers = conn.headers()?;

    // Path with the API prefix removed, e.g. "/api/foo" -> "/foo".
    let (path, params) = {
        let raw = headers.path;
        let (path, params) = split_target(raw);
        (path, params)
    };

    let method = headers.method;
    debug!(
        "Dispatching API request: {} {} body_len={}",
        method, path, filled
    );

    // Snapshot the request headers so handlers can read them through
    // `ApiConnection` without introducing a connection-sized const generic.
    const MAX_REQUEST_HEADERS: usize = 64;
    let mut request_headers = [("", ""); MAX_REQUEST_HEADERS];
    let mut request_headers_len = 0;
    for (name, value) in headers.headers.iter() {
        if request_headers_len == MAX_REQUEST_HEADERS {
            break;
        }
        request_headers[request_headers_len] = (name, value);
        request_headers_len += 1;
    }

    let mut out = [0u8; B];
    let mut api_conn = ApiConnection::new(
        method,
        path,
        params,
        &request_headers[..request_headers_len],
        &buf[..content_length],
        &mut out,
    );
    let found_api = handler.api_router.dispatch(&mut api_conn).await;

    if !found_api {
        debug!("API not found: {} {}", method, path);
        return Ok(false);
    }

    match api_conn.into_response() {
        Some(res) => {
            debug!("API response: {} ({} bytes)", res.status, res.body.len());
            conn.initiate_response(res.status, None, res.headers.as_slice())
                .await?;
            conn.write_all(res.body).await?;
        }
        None => {
            conn.initiate_response(500, Some("NO_RESPONSE"), &[])
                .await?;
        }
    }

    Ok(true)
}

/// Request view and response buffer handed to route handlers. It holds no
/// stream, so it has no connection generics and routes can be stored by value.
pub struct ApiConnection<'a, 'b> {
    method: Method,
    path: &'a str,
    params: Params<'a>,
    request_headers: &'a [(&'a str, &'a str)],
    body: &'a [u8],
    out: &'b mut [u8],
    out_len: usize,
    status: Option<u16>,
    headers: Header,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseError {
    /// `send_response` was already called for this request.
    AlreadySent,
    /// The body does not fit in the response buffer (`B` bytes).
    BodyTooBig,
}

/// Maximum number of headers that can be added to one response.
pub const MAX_HEADERS: usize = 8;

/// Allocation-free response header builder.
///
/// ```rust,ignore
/// let headers = Header::new()
///     .content_type("application/json")
///     .header("Cache-Control", "no-store");
/// conn.send_response(200, headers, body)?;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    entries: [(&'static str, &'static str); MAX_HEADERS],
    len: usize,
}

impl Header {
    pub const fn new() -> Self {
        Self {
            entries: [("", ""); MAX_HEADERS],
            len: 0,
        }
    }

    /// Adds a header. Panics if more than [`MAX_HEADERS`] headers are added.
    pub fn header(mut self, name: &'static str, value: &'static str) -> Self {
        assert!(self.len < MAX_HEADERS, "too many response headers");
        self.entries[self.len] = (name, value);
        self.len += 1;
        self
    }

    /// Convenience builder method for the `Content-Type` header.
    pub fn content_type(self, value: &'static str) -> Self {
        self.header("Content-Type", value)
    }

    pub fn as_slice(&self) -> &[(&'static str, &'static str)] {
        &self.entries[..self.len]
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Default for Header {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> IntoIterator for &'a Header {
    type Item = &'a (&'static str, &'static str);
    type IntoIter = core::slice::Iter<'a, (&'static str, &'static str)>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

/// A finished response, written to the socket by `HttpHandler`.
pub(crate) struct Response<'b> {
    pub status: u16,
    pub headers: Header,
    pub body: &'b [u8],
}

impl<'a, 'b> ApiConnection<'a, 'b> {
    fn new(
        method: Method,
        path: &'a str,
        params: Params<'a>,
        request_headers: &'a [(&'a str, &'a str)],
        body: &'a [u8],
        out: &'b mut [u8],
    ) -> Self {
        Self {
            method,
            path,
            params,
            request_headers,
            body,
            out,
            out_len: 0,
            status: None,
            headers: Header::new(),
        }
    }

    /// Sets the response. Can be called once per request.
    pub fn send_response(
        &mut self,
        status: u16,
        headers: Header,
        body: &[u8],
    ) -> Result<(), ResponseError> {
        if self.status.is_some() {
            return Err(ResponseError::AlreadySent);
        }
        let dst = self
            .out
            .get_mut(..body.len())
            .ok_or(ResponseError::BodyTooBig)?;
        dst.copy_from_slice(body);

        self.out_len = body.len();
        self.status = Some(status);
        self.headers = headers;
        Ok(())
    }

    /// HTTP method of the request (GET, POST, etc.).
    pub fn method(&self) -> Method {
        self.method
    }

    /// Path relative to the API prefix, without the query string.
    pub fn path(&self) -> &str {
        self.path
    }

    /// Query-string parameters for this request.
    pub fn params(&self) -> Params<'a> {
        self.params
    }

    /// Path split into non-empty segments, e.g. `/api/users/42` gives `users`, `42`.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        segments(self.path)
    }

    pub fn body(&self) -> &[u8] {
        self.body
    }

    /// Looks up a request header by name (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&'a str> {
        self.request_headers
            .iter()
            .find(|(header_name, _)| name.eq_ignore_ascii_case(header_name))
            .map(|(_, value)| *value)
    }

    pub(crate) fn into_response(self) -> Option<Response<'b>> {
        let Self {
            out,
            out_len,
            status,
            headers,
            ..
        } = self;
        Some(Response {
            status: status?,
            headers,
            body: &out[..out_len],
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Params<'a> {
    raw: &'a str,
}

impl<'a> Params<'a> {
    pub const fn new(raw: &'a str) -> Self {
        Self { raw }
    }

    /// Iterates `key=value` pairs. Pairs without `=` yield an empty value,
    /// empty pairs (`a=1&&b=2`) are skipped, and nothing here can fail.
    pub fn iter(&self) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.raw
            .split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
    }

    /// First value for `key`, or `None` if it is missing.
    pub fn get(&self, key: &str) -> Option<&'a str> {
        self.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    /// Unknown or malformed params are simply ignored by callers.
    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }
}

/// Splits a raw request target (`/path?query#frag`) into `(path, params)`.
/// The fragment is never sent by well-behaved clients, but it is stripped anyway.
pub fn split_target(target: &str) -> (&str, Params<'_>) {
    let target = target.split_once('#').map_or(target, |(t, _)| t);
    match target.split_once('?') {
        Some((path, query)) => (path, Params::new(query)),
        None => (target, Params::new("")),
    }
}

/// Non-empty path segments, so `//a/b/` yields `a`, `b`.
pub fn segments(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|s| !s.is_empty())
}

/// Extension of the last path segment only, so `/a.b/file` has none.
pub fn extension(path: &str) -> Option<&str> {
    let name = path.rsplit('/').next()?;
    name.rsplit_once('.').map(|(_, ext)| ext)
}

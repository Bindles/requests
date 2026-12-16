//! Request building and the prepared request / response types.

use base64::Engine as _;
use serde::de::DeserializeOwned;

use crate::error::RequestError;
use crate::headers::{checked_set, set_header_pair, validate_header_name, validate_header_value};
use crate::url::Url;

/// Authentication helper stored by [`Request`] and [`crate::Session`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Auth {
    Bearer(String),
    Basic {
        username: String,
        password: Option<String>,
    },
}

impl Auth {
    /// The `Authorization` header value for this helper.
    pub(crate) fn header_value(&self) -> String {
        match self {
            Auth::Bearer(token) => format!("Bearer {token}"),
            Auth::Basic { username, password } => {
                let raw = format!("{}:{}", username, password.as_deref().unwrap_or(""));
                let encoded = base64::engine::general_purpose::STANDARD.encode(raw.as_bytes());
                format!("Basic {encoded}")
            }
        }
    }
}

/// A request that is ready to send: final URL, merged headers and body bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedRequest {
    /// Uppercased HTTP method.
    pub method: String,
    /// Full URL including appended query parameters and any fragment.
    pub url: String,
    /// Header pairs in emission order.
    pub headers: Vec<(String, String)>,
    /// Body bytes (empty when there is no body).
    pub body: Vec<u8>,
}

impl PreparedRequest {
    /// First header whose name matches case-insensitively.
    ///
    /// ```
    /// use requests::PreparedRequest;
    ///
    /// let request = PreparedRequest {
    ///     method: "GET".to_string(),
    ///     url: "https://example.com/".to_string(),
    ///     headers: vec![("X-Trace".to_string(), "abc".to_string())],
    ///     body: Vec::new(),
    /// };
    /// assert_eq!(request.header("x-trace"), Some("abc"));
    /// ```
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Set a header: replace the first case-insensitive match in place, or
    /// append a new pair.
    ///
    /// Invalid names or values (empty or non-token names, control characters
    /// in values) are ignored; use [`Request::header`] and [`Request::prepare`]
    /// to get an [`RequestError::InvalidHeader`] error instead.
    pub fn set_header(&mut self, name: &str, value: &str) {
        if validate_header_name(name).is_ok() && validate_header_value(value).is_ok() {
            set_header_pair(&mut self.headers, name, value);
        }
    }
}

/// A response returned by a [`crate::Transport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// HTTP status code.
    pub status: u16,
    /// Response header pairs as received.
    pub headers: Vec<(String, String)>,
    /// Raw body bytes.
    pub body: Vec<u8>,
    /// URL of the request that produced this response (filled in by
    /// [`crate::Session::send`] with the final request URL).
    pub url: String,
}

impl Response {
    /// Create a response with no headers and an empty URL.
    ///
    /// ```
    /// use requests::Response;
    ///
    /// let response = Response::new(200, "hello");
    /// assert_eq!(response.status, 200);
    /// assert_eq!(response.text(), "hello");
    /// assert!(response.is_success());
    /// ```
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Response {
        Response {
            status,
            headers: Vec::new(),
            body: body.into(),
            url: String::new(),
        }
    }

    /// First header whose name matches case-insensitively.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Body decoded as UTF-8, replacing invalid sequences with `U+FFFD`.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// Deserialize the body as JSON.
    ///
    /// # Errors
    ///
    /// Returns [`RequestError::Decode`] when the body is not valid JSON for
    /// `T`.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, RequestError> {
        serde_json::from_slice(&self.body)
            .map_err(|error| RequestError::Decode(format!("invalid JSON body: {error}")))
    }

    /// `true` for status codes 200 through 299.
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Builder for an HTTP request.
///
/// Builder calls do not validate headers; [`Request::prepare`] validates the
/// URL (already at [`Request::new`]), header names and values and returns a
/// [`PreparedRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    method: String,
    url: Url,
    params: Vec<(String, String)>,
    headers: Vec<(String, String)>,
    auth: Option<Auth>,
    body: Option<Vec<u8>>,
    json_content_type: bool,
}

impl Request {
    /// Start a request for `method` and `url`.
    ///
    /// The method is trimmed and uppercased; it must be a non-empty HTTP token.
    /// The URL is parsed immediately.
    ///
    /// # Errors
    ///
    /// Returns [`RequestError::InvalidUrl`] for an empty or malformed method or
    /// URL, [`RequestError::MissingSchema`] when the URL has no scheme, and
    /// [`RequestError::InvalidSchema`] for schemes other than `http`/`https`.
    pub fn new(method: &str, url: &str) -> Result<Request, RequestError> {
        let upper = method.trim().to_ascii_uppercase();
        if upper.is_empty() || http::Method::from_bytes(upper.as_bytes()).is_err() {
            return Err(RequestError::InvalidUrl(format!(
                "invalid HTTP method {method:?}"
            )));
        }
        Ok(Request {
            method: upper,
            url: Url::parse(url)?,
            params: Vec::new(),
            headers: Vec::new(),
            auth: None,
            body: None,
            json_content_type: false,
        })
    }

    /// Add one query parameter (encoded at [`Request::prepare`]).
    pub fn param(mut self, key: &str, value: &str) -> Request {
        self.params.push((key.to_string(), value.to_string()));
        self
    }

    /// Add several query parameters in order.
    pub fn params(mut self, pairs: &[(&str, &str)]) -> Request {
        self.params.extend(
            pairs
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string())),
        );
        self
    }

    /// Add a raw header. Duplicate names replace the earlier value at
    /// [`Request::prepare`] time (case-insensitive), keeping its position.
    pub fn header(mut self, name: &str, value: &str) -> Request {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    /// Use `Authorization: Bearer <token>`.
    pub fn bearer_auth(mut self, token: &str) -> Request {
        self.auth = Some(Auth::Bearer(token.to_string()));
        self
    }

    /// Use `Authorization: Basic base64(username:password)`.
    ///
    /// `password` of `None` encodes as an empty password (`username:`).
    pub fn basic_auth(mut self, username: &str, password: Option<&str>) -> Request {
        self.auth = Some(Auth::Basic {
            username: username.to_string(),
            password: password.map(str::to_string),
        });
        self
    }

    /// Set the raw body bytes. Replaces any earlier body or `json_body` call
    /// and clears the automatic JSON content type.
    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Request {
        self.body = Some(body.into());
        self.json_content_type = false;
        self
    }

    /// Serialize `value` as compact JSON and use it as the body.
    ///
    /// At [`Request::prepare`] a `Content-Type: application/json` header is
    /// added unless a `Content-Type` header was set explicitly. An explicit
    /// header always wins, regardless of call order.
    pub fn json_body(mut self, value: &serde_json::Value) -> Request {
        let bytes = serde_json::to_vec(value).unwrap_or_else(|_| b"null".to_vec());
        self.body = Some(bytes);
        self.json_content_type = true;
        self
    }

    /// Validate and freeze the request into a [`PreparedRequest`].
    ///
    /// Header order: `Authorization` from auth (if any), then explicit headers
    /// in call order (an explicit `Authorization` header replaces the auth
    /// value in place), then `Content-Type: application/json` for `json_body`
    /// when no explicit content type is present.
    ///
    /// # Errors
    ///
    /// Returns [`RequestError::InvalidHeader`] when a header name or value is
    /// invalid, including an `Authorization` value derived from auth with
    /// control characters.
    pub fn prepare(self) -> Result<PreparedRequest, RequestError> {
        let Request {
            method,
            mut url,
            params,
            headers,
            auth,
            body,
            json_content_type,
        } = self;

        let borrowed: Vec<(&str, &str)> = params
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        url.append_params(&borrowed);

        let mut prepared_headers: Vec<(String, String)> = Vec::new();
        if let Some(auth) = &auth {
            checked_set(&mut prepared_headers, "Authorization", &auth.header_value())?;
        }
        for (name, value) in &headers {
            checked_set(&mut prepared_headers, name, value)?;
        }
        let has_content_type = prepared_headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
        if json_content_type && !has_content_type {
            prepared_headers.push(("Content-Type".to_string(), "application/json".to_string()));
        }

        Ok(PreparedRequest {
            method,
            url: url.to_string(),
            headers: prepared_headers,
            body: body.unwrap_or_default(),
        })
    }
}

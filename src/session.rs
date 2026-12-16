//! Session: default headers/auth, request helpers and redirect handling.

use crate::error::RequestError;
use crate::headers::{checked_set, remove_header, validate_header_name, validate_header_value};
use crate::request::{Auth, PreparedRequest, Request, Response};
use crate::transport::Transport;
use crate::url::{resolve_location, Url};

/// Default maximum number of redirects followed by a session.
const DEFAULT_MAX_REDIRECTS: usize = 10;

/// A client session with default headers, default auth, a transport and a
/// redirect limit.
///
/// Built with [`Session::new`] (no transport) or
/// [`Session::with_transport`]. Builder methods consume and return the session.
pub struct Session {
    transport: Option<Box<dyn Transport>>,
    default_headers: Vec<(String, String)>,
    default_auth: Option<Auth>,
    max_redirects: usize,
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

impl Session {
    /// Create a session with no transport and no defaults.
    ///
    /// Sending through a session without a transport returns
    /// [`RequestError::Transport`].
    pub fn new() -> Session {
        Session {
            transport: None,
            default_headers: Vec::new(),
            default_auth: None,
            max_redirects: DEFAULT_MAX_REDIRECTS,
        }
    }

    /// Create a session that sends through `transport`.
    pub fn with_transport(transport: impl Transport + 'static) -> Session {
        let mut session = Session::new();
        session.transport = Some(Box::new(transport));
        session
    }

    /// Add a default header applied to requests built by this session.
    /// Later defaults with the same name replace earlier ones in place.
    /// Invalid names or values are reported as [`RequestError::InvalidHeader`]
    /// when a request is built or sent.
    pub fn header(mut self, name: &str, value: &str) -> Session {
        self.default_headers
            .push((name.to_string(), value.to_string()));
        self
    }

    /// Set the default `Authorization: Bearer <token>` for this session.
    pub fn bearer_auth(mut self, token: &str) -> Session {
        self.default_auth = Some(Auth::Bearer(token.to_string()));
        self
    }

    /// Set the default Basic authentication for this session.
    pub fn basic_auth(mut self, username: &str, password: Option<&str>) -> Session {
        self.default_auth = Some(Auth::Basic {
            username: username.to_string(),
            password: password.map(str::to_string),
        });
        self
    }

    /// Set the maximum number of redirects followed before
    /// [`RequestError::TooManyRedirects`] is returned (default 10).
    pub fn max_redirects(mut self, max: usize) -> Session {
        self.max_redirects = max;
        self
    }

    /// Send a `GET` request with optional query parameters.
    ///
    /// # Errors
    ///
    /// Returns a [`RequestError`] from building, transport or redirects.
    pub fn get(&mut self, url: &str, params: &[(&str, &str)]) -> Result<Response, RequestError> {
        self.request("GET", url, params, None)
    }

    /// Send a `POST` request with the given body bytes.
    ///
    /// # Errors
    ///
    /// Returns a [`RequestError`] from building, transport or redirects.
    pub fn post(&mut self, url: &str, body: impl Into<Vec<u8>>) -> Result<Response, RequestError> {
        self.request("POST", url, &[], Some(body.into()))
    }

    /// Build and send a request with session defaults merged in.
    ///
    /// Default auth and headers are applied first, then the per-request headers
    /// override them (case-insensitively, keeping the default's position).
    ///
    /// # Errors
    ///
    /// Returns a [`RequestError`] from building, merging, transport or
    /// redirects.
    pub fn request(
        &mut self,
        method: &str,
        url: &str,
        params: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> Result<Response, RequestError> {
        let mut builder = Request::new(method, url)?.params(params);
        if let Some(body) = body {
            builder = builder.body(body);
        }
        self.send_request(builder)
    }

    /// Prepare `request`, merge this session's default auth and headers, and
    /// send it.
    ///
    /// This is the way to combine session defaults with per-request headers or
    /// auth set on a [`Request`] builder.
    ///
    /// # Errors
    ///
    /// Returns a [`RequestError`] from preparing, merging, transport or
    /// redirects.
    pub fn send_request(&mut self, request: Request) -> Result<Response, RequestError> {
        let prepared = self.merge_defaults(request.prepare()?)?;
        self.send(prepared)
    }

    /// Send an already prepared request, following redirects.
    ///
    /// Session default headers and auth are **not** applied here; use
    /// [`Session::send_request`], [`Session::get`], [`Session::post`] or
    /// [`Session::request`] for that. The returned response's `url` is set to
    /// the last request URL.
    ///
    /// # Errors
    ///
    /// Returns [`RequestError::InvalidUrl`], [`RequestError::MissingSchema`],
    /// [`RequestError::InvalidSchema`] or [`RequestError::InvalidHeader`] for
    /// a malformed request, [`RequestError::Transport`] when sending fails,
    /// [`RequestError::TooManyRedirects`] when the redirect limit is exceeded,
    /// and URL resolution errors for bad `Location` values.
    pub fn send(&mut self, prepared: PreparedRequest) -> Result<Response, RequestError> {
        let mut request = prepared;
        let mut current_url = Url::parse(&request.url)?;
        for (name, value) in &request.headers {
            validate_header_name(name)?;
            validate_header_value(value)?;
        }

        let mut followed: usize = 0;
        loop {
            let transport = match self.transport.as_deref() {
                Some(transport) => transport,
                None => {
                    return Err(RequestError::Transport(
                        "no transport configured".to_string(),
                    ))
                }
            };
            let mut response = transport.send(&request)?;

            let is_redirect = matches!(response.status, 301 | 302 | 303 | 307 | 308);
            let location = response.header("location").map(str::to_owned);
            let (Some(location), true) = (location, is_redirect) else {
                response.url = request.url.clone();
                return Ok(response);
            };

            if followed >= self.max_redirects {
                return Err(RequestError::TooManyRedirects {
                    url: request.url.clone(),
                });
            }

            let next_url = resolve_location(&current_url, &location)?;
            let status = response.status;
            let was_post = request.method.eq_ignore_ascii_case("POST");
            if status == 303 || (matches!(status, 301 | 302) && was_post) {
                request.method = "GET".to_string();
                request.body.clear();
                remove_header(&mut request.headers, "Content-Type");
            }
            if !current_url.same_origin(&next_url) {
                remove_header(&mut request.headers, "Authorization");
            }
            request.url = next_url.to_string();
            current_url = next_url;
            followed += 1;
        }
    }

    /// Overlay session default auth and headers underneath the request's own
    /// headers.
    fn merge_defaults(&self, request: PreparedRequest) -> Result<PreparedRequest, RequestError> {
        let PreparedRequest {
            method,
            url,
            headers,
            body,
        } = request;
        let mut merged_headers: Vec<(String, String)> = Vec::new();
        if let Some(auth) = &self.default_auth {
            checked_set(&mut merged_headers, "Authorization", &auth.header_value())?;
        }
        for (name, value) in &self.default_headers {
            checked_set(&mut merged_headers, name, value)?;
        }
        for (name, value) in &headers {
            checked_set(&mut merged_headers, name, value)?;
        }
        Ok(PreparedRequest {
            method,
            url,
            headers: merged_headers,
            body,
        })
    }
}

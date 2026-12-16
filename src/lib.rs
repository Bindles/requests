#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! HTTP request building, sessions, redirects and JSON decoding shaped like
//! Python's `requests`, over a pluggable [`Transport`] trait.
//!
//! The crate has no built-in network transport: build requests with [`Request`],
//! send them through a [`Session`] or directly through a [`Transport`]
//! implementation, and test with the built-in [`MockTransport`].
//!
//! ```
//! use requests::{MockTransport, Request, Response, Session};
//!
//! let mut transport = MockTransport::new();
//! transport.push(Response {
//!     status: 200,
//!     headers: vec![("Content-Type".to_string(), "application/json".to_string())],
//!     body: br#"{"ok":true}"#.to_vec(),
//!     url: String::new(),
//! });
//! let mut session = Session::with_transport(transport);
//! let response = session
//!     .get("https://api.example.com/items", &[("page", "2")])
//!     .unwrap();
//! assert_eq!(response.status, 200);
//! assert_eq!(response.url, "https://api.example.com/items?page=2");
//! let value: serde_json::Value = response.json().unwrap();
//! assert_eq!(value["ok"], true);
//!
//! let prepared = Request::new("POST", "https://api.example.com/items")
//!     .unwrap()
//!     .bearer_auth("token")
//!     .json_body(&serde_json::json!({"name": "café"}))
//!     .prepare()
//!     .unwrap();
//! assert_eq!(prepared.header("content-type"), Some("application/json"));
//! assert_eq!(prepared.header("authorization"), Some("Bearer token"));
//! ```
//!
//! # Behaviour
//!
//! - URLs must be absolute `http` or `https` URLs with a host. The scheme is
//!   lowercased; the rest is kept as given. Surrounding Unicode whitespace is
//!   trimmed; whitespace and control characters inside a URL are rejected.
//!   Userinfo (`user@host`) is not supported.
//! - Query parameters are serialized with `form_urlencoded` (spaces become
//!   `+`) and appended after any existing query string, before the fragment.
//! - Header names and values are validated with the `http` crate. Control
//!   characters (including CR, LF and NUL) in values are rejected with
//!   [`RequestError::InvalidHeader`].
//! - A [`Session`] merges its default auth and headers into requests built with
//!   [`Session::get`], [`Session::post`], [`Session::request`] and
//!   [`Session::send_request`]; per-request headers and auth override the
//!   defaults (names are compared case-insensitively). [`Session::send`] sends
//!   a prepared request as is.
//! - Redirects: 301, 302, 303, 307 and 308 responses that carry a `Location`
//!   header are followed up to the configured limit (default 10). 303 always
//!   switches to `GET`; 301 and 302 switch a `POST` to `GET`; both drop the
//!   body and `Content-Type`. 307 and 308 keep the method and body.
//!   `Authorization` is removed when the redirect changes the origin (scheme,
//!   host or effective port). The final [`Response::url`] is the last request
//!   URL. A redirect status without a `Location` header is returned as is.
//!
//! # Limits
//!
//! - No real network transport, TLS, proxies, cookie jar, connection pooling,
//!   timeouts, retries, streaming bodies, multipart uploads or content
//!   decompression. Implement [`Transport`] to connect a real HTTP client.
//! - Only Basic and Bearer authentication helpers; no digest or OAuth.
//! - Redirect `Location` values must be `http`/`https` URLs or relative
//!   references; other schemes fail with [`RequestError::InvalidSchema`].
//! - URL parsing is intentionally small; hostnames are not IDNA-normalized,
//!   IPv6 zone IDs are not accepted, and paths are not percent-encoded for you.
//! - [`RequestError`] has no separate variant for an invalid method; an empty
//!   or malformed method is reported as [`RequestError::InvalidUrl`].

mod error;
mod headers;
mod request;
mod session;
mod transport;
mod url;

pub use error::RequestError;
pub use request::{PreparedRequest, Request, Response};
pub use session::Session;
pub use transport::{MockTransport, Transport};

use thiserror::Error;

/// Errors returned by request building, sending, redirects and decoding.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RequestError {
    /// The URL is syntactically invalid (empty, missing host, bad port, bad
    /// IPv6 literal, whitespace, unsupported userinfo) or the HTTP method is
    /// empty or malformed.
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    /// A header name is not a valid HTTP token, or a header value contains a
    /// forbidden control character.
    #[error("invalid header: {0}")]
    InvalidHeader(String),
    /// The transport failed, had no queued response, or no transport was
    /// configured for the session.
    #[error("transport error: {0}")]
    Transport(String),
    /// A redirect chain went past the session's redirect limit. `url` is the
    /// last URL that was requested before the limit was hit.
    #[error("too many redirects (last URL: {url})")]
    TooManyRedirects {
        /// The last request URL in the redirect chain.
        url: String,
    },
    /// A response body could not be decoded (for example invalid JSON).
    #[error("decode error: {0}")]
    Decode(String),
    /// The URL has no scheme; include `http://` or `https://`.
    #[error("URL has no scheme; include http:// or https://")]
    MissingSchema,
    /// The URL uses a scheme other than `http` or `https`. The payload is the
    /// lowercased scheme name.
    #[error("unsupported URL scheme: {0}")]
    InvalidSchema(String),
}

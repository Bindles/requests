//! Minimal URL parsing and redirect location resolution.

use std::fmt;

use crate::error::RequestError;

/// A parsed absolute `http` or `https` URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Url {
    /// Lowercased scheme: `http` or `https`.
    pub scheme: String,
    /// Host as given, with brackets for IPv6 literals (`[::1]`).
    pub host: String,
    /// Explicit port, if the URL had one.
    pub port: Option<u16>,
    /// Path starting with `/` (default `/`).
    pub path: String,
    /// Raw query string without the leading `?`.
    pub query: Option<String>,
    /// Raw fragment without the leading `#`.
    pub fragment: Option<String>,
}

impl Url {
    /// Parse an absolute `http`/`https` URL.
    ///
    /// Surrounding Unicode whitespace is trimmed. Internal whitespace or
    /// control characters, userinfo, missing or malformed hosts, bad ports and
    /// non-`http`/`https` schemes are rejected.
    pub fn parse(input: &str) -> Result<Url, RequestError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(RequestError::InvalidUrl("empty URL".to_string()));
        }
        if trimmed
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '\u{7f}')
        {
            return Err(RequestError::InvalidUrl(
                "URL contains whitespace or control characters".to_string(),
            ));
        }
        let Some(marker) = trimmed.find("://") else {
            return Err(RequestError::MissingSchema);
        };
        let scheme_raw = &trimmed[..marker];
        if scheme_raw.is_empty()
            || !scheme_raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            return Err(RequestError::MissingSchema);
        }
        let scheme = scheme_raw.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(RequestError::InvalidSchema(scheme));
        }
        let rest = &trimmed[marker + 3..];

        let (rest, fragment) = match rest.find('#') {
            Some(index) => (&rest[..index], Some(rest[index + 1..].to_string())),
            None => (rest, None),
        };
        let (rest, query) = match rest.find('?') {
            Some(index) => (&rest[..index], Some(rest[index + 1..].to_string())),
            None => (rest, None),
        };
        let (authority, path) = match rest.find('/') {
            Some(index) => (&rest[..index], rest[index..].to_string()),
            None => (rest, "/".to_string()),
        };
        if authority.is_empty() {
            return Err(RequestError::InvalidUrl("missing host".to_string()));
        }
        if authority.contains('@') {
            return Err(RequestError::InvalidUrl(
                "userinfo in URLs is not supported".to_string(),
            ));
        }

        let (host, port_raw) = split_authority(authority)?;
        let port = match port_raw {
            Some(raw) => Some(parse_port(raw)?),
            None => None,
        };
        Ok(Url {
            scheme,
            host,
            port,
            path,
            query,
            fragment,
        })
    }

    /// `host` plus `:port` when an explicit port is present.
    pub fn authority(&self) -> String {
        match self.port {
            Some(port) => format!("{}:{port}", self.host),
            None => self.host.clone(),
        }
    }

    /// Append query parameters with `form_urlencoded`, keeping any existing
    /// query string first. Parameters are inserted before the fragment.
    pub fn append_params(&mut self, pairs: &[(&str, &str)]) {
        if pairs.is_empty() {
            return;
        }
        let encoded = form_urlencoded::Serializer::new(String::new())
            .extend_pairs(pairs.iter().copied())
            .finish();
        match &mut self.query {
            Some(existing) if !existing.is_empty() => {
                existing.push('&');
                existing.push_str(&encoded);
            }
            _ => self.query = Some(encoded),
        }
    }

    fn effective_port(&self) -> u16 {
        match self.port {
            Some(port) => port,
            None if self.scheme == "https" => 443,
            None => 80,
        }
    }

    /// Same scheme, host (case-insensitive) and effective port.
    pub fn same_origin(&self, other: &Url) -> bool {
        self.scheme == other.scheme
            && self.host.eq_ignore_ascii_case(&other.host)
            && self.effective_port() == other.effective_port()
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}://{}", self.scheme, self.authority())?;
        f.write_str(&self.path)?;
        if let Some(query) = &self.query {
            write!(f, "?{query}")?;
        }
        if let Some(fragment) = &self.fragment {
            write!(f, "#{fragment}")?;
        }
        Ok(())
    }
}

fn split_authority(authority: &str) -> Result<(String, Option<&str>), RequestError> {
    if authority.starts_with('[') {
        let Some(close) = authority.find(']') else {
            return Err(RequestError::InvalidUrl(
                "unterminated IPv6 host".to_string(),
            ));
        };
        let inside = &authority[1..close];
        if inside.is_empty()
            || !inside.contains(':')
            || !inside
                .chars()
                .all(|ch| ch.is_ascii_hexdigit() || ch == ':' || ch == '.')
        {
            return Err(RequestError::InvalidUrl(format!(
                "invalid IPv6 host: {inside:?}"
            )));
        }
        let host = authority[..=close].to_string();
        let after = &authority[close + 1..];
        if after.is_empty() {
            return Ok((host, None));
        }
        match after.strip_prefix(':') {
            Some(port) => Ok((host, Some(port))),
            None => Err(RequestError::InvalidUrl(
                "unexpected characters after IPv6 host".to_string(),
            )),
        }
    } else {
        let (host_raw, port_raw) = match authority.rfind(':') {
            Some(index) => (&authority[..index], Some(&authority[index + 1..])),
            None => (authority, None),
        };
        if host_raw.contains(':') {
            return Err(RequestError::InvalidUrl(
                "IPv6 hosts must be enclosed in brackets".to_string(),
            ));
        }
        validate_host(host_raw)?;
        Ok((host_raw.to_string(), port_raw))
    }
}

fn validate_host(host: &str) -> Result<(), RequestError> {
    if host.is_empty() {
        return Err(RequestError::InvalidUrl("missing host".to_string()));
    }
    if host.chars().all(|ch| ch == '.') {
        return Err(RequestError::InvalidUrl(format!("invalid host: {host:?}")));
    }
    if host.chars().any(|ch| {
        matches!(
            ch,
            '@' | '['
                | ']'
                | ':'
                | '/'
                | '?'
                | '#'
                | '"'
                | '<'
                | '>'
                | '\\'
                | '^'
                | '|'
                | '{'
                | '}'
                | '%'
                | '`'
        )
    }) {
        return Err(RequestError::InvalidUrl(format!("invalid host: {host:?}")));
    }
    Ok(())
}

fn parse_port(raw: &str) -> Result<u16, RequestError> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(RequestError::InvalidUrl(format!("invalid port {raw:?}")));
    }
    raw.parse::<u16>()
        .map_err(|_| RequestError::InvalidUrl(format!("invalid port {raw:?}")))
}

/// Resolve a redirect `Location` value against the URL that produced it.
///
/// Supports absolute URLs, scheme-relative (`//host/path`), root-relative
/// (`/path`), query-only (`?a=b`), fragment-only (`#frag`) and relative path
/// references (including `.` and `..` segments).
pub(crate) fn resolve_location(base: &Url, location: &str) -> Result<Url, RequestError> {
    let loc = location.trim();
    if loc.is_empty() {
        return Err(RequestError::InvalidUrl(
            "empty redirect Location".to_string(),
        ));
    }
    if loc.starts_with("//") {
        return Url::parse(&format!("{}:{}", base.scheme, loc));
    }
    if let Some(colon) = scheme_colon(loc) {
        let scheme = loc[..colon].to_ascii_lowercase();
        if scheme == "http" || scheme == "https" {
            if loc[colon..].starts_with("://") {
                return Url::parse(loc);
            }
            return Err(RequestError::InvalidUrl(format!(
                "URL scheme must be followed by //: {loc:?}"
            )));
        }
        return Err(RequestError::InvalidSchema(scheme));
    }
    if loc.starts_with('/') {
        return Url::parse(&format!("{}://{}{}", base.scheme, base.authority(), loc));
    }
    if loc.starts_with('?') {
        return Url::parse(&format!(
            "{}://{}{}{}",
            base.scheme,
            base.authority(),
            base.path,
            loc
        ));
    }
    if loc.starts_with('#') {
        let mut full = format!("{}://{}{}", base.scheme, base.authority(), base.path);
        if let Some(query) = &base.query {
            full.push('?');
            full.push_str(query);
        }
        full.push_str(loc);
        return Url::parse(&full);
    }

    // Relative path reference, optionally followed by a query and/or fragment.
    let cut = loc.find(['?', '#']).unwrap_or(loc.len());
    let (relative_path, suffix) = loc.split_at(cut);
    let directory = match base.path.rfind('/') {
        Some(index) => &base.path[..=index],
        None => "/",
    };
    let combined = format!("{directory}{relative_path}");
    let normalized = remove_dot_segments(&combined);
    Url::parse(&format!(
        "{}://{}{}{}",
        base.scheme,
        base.authority(),
        normalized,
        suffix
    ))
}

/// Index of the `:` that ends a URL scheme at the start of `input`, if any.
fn scheme_colon(input: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_alphabetic() {
        return None;
    }
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b':' {
            return Some(index);
        }
        if !(byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')) {
            return None;
        }
    }
    None
}

/// Remove `.` and `..` segments from an absolute path (RFC 3986 style).
fn remove_dot_segments(path: &str) -> String {
    let trailing_slash = path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..");
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    let mut out = String::from("/");
    out.push_str(&segments.join("/"));
    if trailing_slash && !out.ends_with('/') {
        out.push('/');
    }
    out
}

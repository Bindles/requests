use http::header::{HeaderName, HeaderValue};

use crate::error::RequestError;

/// Validate a header name: it must be a non-empty HTTP token.
pub(crate) fn validate_header_name(name: &str) -> Result<(), RequestError> {
    HeaderName::from_bytes(name.as_bytes())
        .map(|_| ())
        .map_err(|_| RequestError::InvalidHeader(format!("invalid header name {name:?}")))
}

/// Validate a header value: visible ASCII, obs-text and horizontal tab are
/// accepted; CR, LF, NUL and other control characters are rejected.
pub(crate) fn validate_header_value(value: &str) -> Result<(), RequestError> {
    HeaderValue::from_bytes(value.as_bytes())
        .map(|_| ())
        .map_err(|_| RequestError::InvalidHeader(format!("invalid header value {value:?}")))
}

/// Set a header in place: replace the value of the first case-insensitive
/// match (keeping its position and original name) or append a new pair.
pub(crate) fn set_header_pair(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    if let Some(existing) = headers
        .iter_mut()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
    {
        existing.1 = value.to_string();
    } else {
        headers.push((name.to_string(), value.to_string()));
    }
}

/// Validate and set a header pair.
pub(crate) fn checked_set(
    headers: &mut Vec<(String, String)>,
    name: &str,
    value: &str,
) -> Result<(), RequestError> {
    validate_header_name(name)?;
    validate_header_value(value)?;
    set_header_pair(headers, name, value);
    Ok(())
}

/// Remove every header whose name matches case-insensitively.
pub(crate) fn remove_header(headers: &mut Vec<(String, String)>, name: &str) {
    headers.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
}

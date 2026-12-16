# requests

[![CI](https://github.com/Bindles/requests/actions/workflows/ci.yml/badge.svg)](https://github.com/Bindles/requests/actions/workflows/ci.yml)

HTTP request building, sessions, redirects and JSON decoding shaped like
Python's `requests`, over a pluggable `Transport` trait and a deterministic
in-memory `MockTransport` for tests.

**Ports:** requests (PyPI: `requests`)

Part of [#rustports](https://github.com/Bindles/bindles#rust-ports-rustports).

Online: [GitHub][port-repo] · [Docs][port-docs] ·
[How and why][port-blog] · [Map][port-map].

[port-repo]: https://github.com/Bindles/requests
[port-docs]: https://bindles-rust-ports-7k5h3q.freebuff.site/docs/requests
[port-blog]: https://bindles-rust-ports-7k5h3q.freebuff.site/blog/requests-how-and-why
[port-map]: https://github.com/Bindles/bindles#rust-ports-rustports

## Install

Not on crates.io yet. Use a git dependency:

```toml
[dependencies]
requests = { git = "https://github.com/Bindles/requests" }
```

Dependencies: `http`, `form_urlencoded`, `base64`, `serde`, `serde_json`,
`thiserror` (`percent-encoding` is frozen in the workspace manifest and unused
directly).

## Quick start

```rust
use requests::{MockTransport, Request, Response, Session};

fn main() {
    // Build a request without sending it.
    let prepared = Request::new("POST", "https://api.example.com/items?draft=1")
        .unwrap()
        .param("notify", "yes")
        .header("X-Request-Id", "abc-123")
        .bearer_auth("secret-token")
        .json_body(&serde_json::json!({"name": "café"}))
        .prepare()
        .unwrap();
    assert_eq!(
        prepared.url,
        "https://api.example.com/items?draft=1&notify=yes"
    );
    assert_eq!(prepared.header("authorization"), Some("Bearer secret-token"));
    assert_eq!(prepared.header("content-type"), Some("application/json"));
    assert_eq!(
        prepared.body,
        serde_json::to_vec(&serde_json::json!({"name": "café"})).unwrap()
    );

    // Send through a session with a queued mock response.
    let mut transport = MockTransport::new();
    transport.push(Response {
        status: 200,
        headers: vec![("Content-Type".to_string(), "application/json".to_string())],
        body: br#"{"ok":true}"#.to_vec(),
        url: String::new(),
    });
    let mut session = Session::with_transport(transport)
        .header("X-Api-Key", "key-1")
        .bearer_auth("session-token");

    let response = session
        .get("https://api.example.com/items", &[("page", "2")])
        .unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.url, "https://api.example.com/items?page=2");
    let value: serde_json::Value = response.json().unwrap();
    assert_eq!(value["ok"], true);
}
```

## API

| Item | Description |
|---|---|
| `RequestError` | `InvalidUrl(String)`, `InvalidHeader(String)`, `Transport(String)`, `TooManyRedirects { url }`, `Decode(String)`, `MissingSchema`, `InvalidSchema(String)`; implements `Error`, `Display`, `Clone`, `PartialEq`, `Eq`. |
| `PreparedRequest` | Public fields `method`, `url`, `headers: Vec<(String, String)>`, `body: Vec<u8>`; `header(name)` (case-insensitive first match), `set_header(name, value)` (replace first match in place or append; invalid pairs ignored). |
| `Response` | Public fields `status`, `headers`, `body`, `url`; `header(name)`, `text()` (UTF-8 lossy), `json::<T>()` (`Decode` on failure), `is_success()` (200–299); extra constructor `Response::new(status, body)`. |
| `Transport` | `fn send(&self, request: &PreparedRequest) -> Result<Response, RequestError>`. Implement it to connect a real HTTP client. |
| `MockTransport` | `new()`, `push(response)` (FIFO queue), `with_handler(closure)`, `requests()` (recorded requests in order). `Default` is empty. |
| `Request::new(method, url)` | Validate and start a builder; method is trimmed and uppercased. |
| `.param(key, value)` / `.params(&[(k, v)])` | Append query parameters in order (serialized at `prepare`). |
| `.header(name, value)` | Add a raw header (validated at `prepare`). |
| `.bearer_auth(token)` / `.basic_auth(user, Option<password>)` | Set `Authorization: Bearer …` or `Basic base64(user:pass)` (`None` means empty password). |
| `.body(bytes)` / `.json_body(&Value)` | Set raw bytes, or compact JSON with an automatic `Content-Type: application/json`. |
| `.prepare()` | Validate headers and freeze into a `PreparedRequest`. |
| `Session::new()` | Session with no transport and no defaults; sending returns `RequestError::Transport`. |
| `Session::with_transport(transport)` | Session using the given transport. `Default` is `new()`. |
| `.header(name, value)` / `.bearer_auth(token)` / `.basic_auth(user, Option<password>)` | Session defaults. |
| `.max_redirects(n)` | Redirect limit, default 10. |
| `.get(url, params)` / `.post(url, body)` / `.request(method, url, params, body)` | Build with session defaults merged and send. |
| `.send_request(request)` | Extra helper: prepare a `Request`, merge session defaults, send (allows per-request headers/auth to override defaults). |
| `.send(prepared)` | Send a prepared request as is (no session defaults) and follow redirects. |

## Behaviour

- **URLs.** Absolute `http`/`https` URLs only. The scheme is lowercased; host
  case and path/query/fragment are kept as given after surrounding Unicode
  whitespace is trimmed. Default path is `/`. Explicit ports are kept (default
  port is still used for origin comparison). IPv6 literals must be bracketed
  (`http://[::1]:8080/`). Whitespace or control characters inside a URL (ASCII
  or Unicode, including non-breaking spaces), userinfo (`user@host`),
  empty/malformed hosts, bare IPv6, bad ports and non-`http`/`https` schemes are
  rejected. Missing scheme gives `MissingSchema`; another scheme gives
  `InvalidSchema(scheme)`; other malformed URLs give `InvalidUrl`. An empty or
  malformed method also gives `InvalidUrl`.
- **Query parameters.** Encoded with `form_urlencoded` (space becomes `+`).
  Existing query strings stay first, new parameters follow (`?a=1&b=2`), and a
  repeated key is appended, never replaced. Parameters are inserted before the
  fragment; the fragment is kept in `PreparedRequest.url`.
- **Headers.** Names must be HTTP tokens and values may contain visible ASCII,
  obs-text (non-ASCII UTF-8 bytes) and tabs; CR, LF, NUL and other control
  characters give `InvalidHeader` (validation uses the `http` crate). Setting a
  name that already exists replaces the first match in place, keeping its
  position and original spelling. An explicit `Authorization` header overrides
  `bearer_auth`/`basic_auth`, regardless of call order.
- **Bodies.** `.body` accepts `&str`, `String`, `Vec<u8>` and similar.
  `.json_body`
  stores compact JSON and adds `Content-Type: application/json` unless a
  `Content-Type` header was set explicitly (any case). The last body call wins.
- **Session defaults.** Default auth is applied first, then default headers,
  then per-request headers/auth via the replace-in-place rule. This applies to
  `get`, `post`, `request` and `send_request`. `send` does not apply defaults.
  Invalid default headers or auth values give `InvalidHeader` when used.
- **Responses.** `header` is case-insensitive and returns the first match;
  `text` is lossy UTF-8; `json` maps serde errors to `Decode`; `is_success` is
  200–299. `Session::send` sets the final `Response.url` to the last request
  URL, overriding any URL supplied by the transport.
- **Redirects.** Statuses 301, 302, 303, 307 and 308 with a `Location` header
  are followed. The limit is the number of redirects followed (`max_redirects`,
  default 10); when another redirect response arrives at the limit,
  `TooManyRedirects { url }` carries the last requested URL. `Location` is
  resolved against the current URL: absolute, scheme-relative (`//host/path`),
  root-relative (`/path`), relative paths with `.`/`..` removal, query-only
  (`?a=b`), fragment-only (`#f`) and leading/trailing whitespace trimming.
  - 303 always switches to `GET` and clears the body and `Content-Type`.
  - 301 and 302 switch a `POST` to `GET` and clear the body and `Content-Type`;
    other methods keep their method and body.
  - 307 and 308 keep the method, body and headers.
  - `Authorization` is removed when the redirect changes the origin (scheme,
    host or effective port); same-origin redirects keep it.
  - A redirect status without `Location` is returned as-is; a non-redirect
    status with `Location` is never followed.
  - Transport errors pass through unchanged; an invalid or empty `Location`
    returns a URL error.
- **MockTransport.** Records every request before answering (including requests
  that fail with an empty queue). A handler takes precedence over queued
  responses. An empty queue returns `Transport("no queued response")`; a session
  without a transport returns `Transport("no transport configured")`.

## Divergences and limits

- No built-in network transport, TLS, proxies, cookie jar, connection pooling,
  timeouts, retries, streaming/chunked bodies, multipart uploads or automatic
  decompression. Only `MockTransport` ships with the crate; implement
  `Transport` for real I/O.
- Authentication helpers cover Basic and Bearer only (no digest, OAuth, netrc
  or redirect auth re-application).
- URL handling is hand-written and smaller than Python's `urllib3` parser:
  no IDNA/Punycode normalization, no IPv6 zone IDs, no percent-encoding of
  paths or fragments (spaces in URLs must already be encoded), and no URL
  userinfo (`http://user:pass@host/` is rejected).
- `RequestError` has no dedicated method error; an invalid method is reported
  as `InvalidUrl`.
- `PreparedRequest::set_header` cannot return an error, so invalid pairs are
  ignored silently; use `Request::header` + `Request::prepare` for typed errors.
- `Session::send` sends a prepared request as is. Use `Session::send_request`
  (extra helper, not in Python `requests`) or `get`/`post`/`request` to merge
  session defaults. There is no per-request `headers=` argument on `get`/`post`.
- `Response.json` does not decode other encodings and does not strip a BOM.
- Redirect `Location` handling has no support for non-`http` schemes; an empty
  `Location` is an `InvalidUrl` error rather than ignored.
- `TooManyRedirects.url` is the URL of the last request sent (the one whose
  redirect response exceeded the limit), not the unfollowed target.

## Tests

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
```

The suite has 35 integration tests in `tests/request.rs` (15) and
`tests/session.rs` (20) plus 4 doctests: URL parsing and errors (including
Unicode whitespace rejection), method validation, query encoding, headers,
auth, bodies/JSON, response helpers, mock transport queue/handler/recording,
session defaults and overrides, every redirect status and `Location` form,
redirect limits, cross-origin `Authorization` stripping, validation errors and
transport error propagation.

## License

MIT. See [LICENSE](LICENSE).

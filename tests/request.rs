use std::sync::{Arc, Mutex};

use requests::{MockTransport, PreparedRequest, Request, RequestError, Response, Transport};
use serde::Deserialize;

fn prepared(method: &str, url: &str) -> PreparedRequest {
    PreparedRequest {
        method: method.to_string(),
        url: url.to_string(),
        headers: Vec::new(),
        body: Vec::new(),
    }
}

fn response(status: u16, headers: &[(&str, &str)], body: &str) -> Response {
    Response {
        status,
        headers: headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        body: body.as_bytes().to_vec(),
        url: String::new(),
    }
}

#[test]
fn url_normalization_and_parsing() {
    let cases = [
        ("http://example.com", "http://example.com/"),
        (
            "https://Example.COM:8443/a/b?x=1#frag",
            "https://Example.COM:8443/a/b?x=1#frag",
        ),
        ("HTTP://example.com/Path", "http://example.com/Path"),
        ("http://[::1]:8080/x", "http://[::1]:8080/x"),
        ("http://[2001:db8::1]/", "http://[2001:db8::1]/"),
        ("http://example.com?x=1", "http://example.com/?x=1"),
        ("  http://example.com/pad  ", "http://example.com/pad"),
        ("https://example.com:443/", "https://example.com:443/"),
        ("http://localhost:8080", "http://localhost:8080/"),
    ];
    for (input, expected) in cases {
        let request = Request::new("get", input).unwrap().prepare().unwrap();
        assert_eq!(request.method, "GET");
        assert_eq!(request.url, expected, "input={input}");
        assert!(request.headers.is_empty());
        assert!(request.body.is_empty());
    }
}

#[test]
fn url_parse_errors() {
    assert_eq!(
        Request::new("GET", "example.com/path").unwrap_err(),
        RequestError::MissingSchema
    );
    assert_eq!(
        Request::new("GET", "mailto:user@example.com").unwrap_err(),
        RequestError::MissingSchema
    );
    assert_eq!(
        Request::new("GET", "://host/").unwrap_err(),
        RequestError::MissingSchema
    );
    assert!(matches!(
        Request::new("GET", "").unwrap_err(),
        RequestError::InvalidUrl(_)
    ));
    assert!(matches!(
        Request::new("GET", "   ").unwrap_err(),
        RequestError::InvalidUrl(_)
    ));
    assert_eq!(
        Request::new("GET", "ftp://example.com/file").unwrap_err(),
        RequestError::InvalidSchema("ftp".to_string())
    );
    assert_eq!(
        Request::new("GET", "HTTP://example.com/")
            .unwrap()
            .prepare()
            .unwrap()
            .url,
        "http://example.com/"
    );
    assert_eq!(
        Request::new("GET", "file:///etc/passwd").unwrap_err(),
        RequestError::InvalidSchema("file".to_string())
    );

    let bad_urls = [
        "http://",
        "http:///path",
        "http://exa mple.com/",
        "http://host:99999/",
        "http://host:abc/",
        "http://host:/",
        "http://[::1/x",
        "http://[::1]x/",
        "http://[::1]:/",
        "http://[::1]:notaport/",
        "http://user@host/",
        "http://user:pass@host/",
        "http://::1/x",
        "http://host:1:2/",
        "http://./",
        "http://host/pa th",
        "http://exa\tmple.com/",
        "http://host\u{7f}/",
        "http://ex%61mple.com/",
        "http://[fe80::1%25eth0]/",
    ];
    for bad in bad_urls {
        let error = Request::new("GET", bad).unwrap_err();
        assert!(
            matches!(error, RequestError::InvalidUrl(_)),
            "bad={bad:?} error={error:?}"
        );
    }
}

#[test]
fn method_validation() {
    assert_eq!(
        Request::new("post", "http://example.com/")
            .unwrap()
            .prepare()
            .unwrap()
            .method,
        "POST"
    );
    assert_eq!(
        Request::new("  delete ", "http://example.com/")
            .unwrap()
            .prepare()
            .unwrap()
            .method,
        "DELETE"
    );
    assert_eq!(
        Request::new("M-SEARCH", "http://example.com/")
            .unwrap()
            .prepare()
            .unwrap()
            .method,
        "M-SEARCH"
    );
    // Surrounding whitespace is trimmed, so a trailing CR/LF is accepted.
    assert_eq!(
        Request::new("GET\r\n", "http://example.com/")
            .unwrap()
            .prepare()
            .unwrap()
            .method,
        "GET"
    );
    for bad in ["", "   ", "GE T", "GE\r\nT", "GE(T)", "GET/1"] {
        let error = Request::new(bad, "http://example.com/").unwrap_err();
        assert!(
            matches!(error, RequestError::InvalidUrl(_)),
            "method={bad:?} error={error:?}"
        );
    }
}

#[test]
fn params_encoding_and_append() {
    let request = Request::new("GET", "http://example.com/search")
        .unwrap()
        .param("q", "hello world")
        .param("a&b", "c=d")
        .prepare()
        .unwrap();
    assert_eq!(
        request.url,
        "http://example.com/search?q=hello+world&a%26b=c%3Dd"
    );

    let request = Request::new("GET", "http://example.com/items?page=1&sort=asc#top")
        .unwrap()
        .params(&[("page", "2"), ("filter", "a b")])
        .prepare()
        .unwrap();
    assert_eq!(
        request.url,
        "http://example.com/items?page=1&sort=asc&page=2&filter=a+b#top"
    );

    let request = Request::new("GET", "http://example.com/items?")
        .unwrap()
        .param("x", "1")
        .prepare()
        .unwrap();
    assert_eq!(request.url, "http://example.com/items?x=1");

    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .param("name", "café")
        .prepare()
        .unwrap();
    assert_eq!(request.url, "http://example.com/?name=caf%C3%A9");

    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .param("empty", "")
        .prepare()
        .unwrap();
    assert_eq!(request.url, "http://example.com/?empty=");

    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .param("k", "1")
        .param("k", "2")
        .prepare()
        .unwrap();
    assert_eq!(request.url, "http://example.com/?k=1&k=2");

    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .params(&[])
        .prepare()
        .unwrap();
    assert_eq!(request.url, "http://example.com/");
}

#[test]
fn headers_case_insensitive_and_replace() {
    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .header("X-Test", "one")
        .header("x-test", "two")
        .header("X-Other", "three")
        .prepare()
        .unwrap();
    assert_eq!(request.header("x-test"), Some("two"));
    assert_eq!(request.header("X-TEST"), Some("two"));
    assert_eq!(request.header("X-Other"), Some("three"));
    assert_eq!(request.header("Missing"), None);
    assert_eq!(
        request.headers,
        vec![
            ("X-Test".to_string(), "two".to_string()),
            ("X-Other".to_string(), "three".to_string()),
        ]
    );
}

#[test]
fn invalid_headers_rejected() {
    for name in ["", "Bad Name", "Bad:Name", "Bad\r\nName", "Naïve", "X\tY"] {
        let result = Request::new("GET", "http://example.com/")
            .unwrap()
            .header(name, "value")
            .prepare();
        assert!(
            matches!(result, Err(RequestError::InvalidHeader(_))),
            "name={name:?}"
        );
    }
    for value in [
        "line\r\nbreak",
        "null\0byte",
        "bell\u{7}",
        "del\u{7f}",
        "tab\nhere",
    ] {
        let result = Request::new("GET", "http://example.com/")
            .unwrap()
            .header("X-Test", value)
            .prepare();
        assert!(
            matches!(result, Err(RequestError::InvalidHeader(_))),
            "value={value:?}"
        );
    }

    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .header("X-Empty", "")
        .prepare()
        .unwrap();
    assert_eq!(request.header("x-empty"), Some(""));

    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .header("X-Name", "café")
        .prepare()
        .unwrap();
    assert_eq!(request.header("X-Name"), Some("café"));

    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .header("X-Tab", "a\tb")
        .prepare()
        .unwrap();
    assert_eq!(request.header("x-tab"), Some("a\tb"));
}

#[test]
fn auth_headers() {
    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .bearer_auth("tok123")
        .prepare()
        .unwrap();
    assert_eq!(request.header("Authorization"), Some("Bearer tok123"));

    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .basic_auth("user", Some("pass"))
        .prepare()
        .unwrap();
    assert_eq!(request.header("Authorization"), Some("Basic dXNlcjpwYXNz"));

    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .basic_auth("Aladdin", Some("open sesame"))
        .prepare()
        .unwrap();
    assert_eq!(
        request.header("Authorization"),
        Some("Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==")
    );

    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .basic_auth("user", None)
        .prepare()
        .unwrap();
    assert_eq!(request.header("Authorization"), Some("Basic dXNlcjo="));

    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .bearer_auth("ignored")
        .header("Authorization", "Custom abc")
        .prepare()
        .unwrap();
    assert_eq!(request.header("Authorization"), Some("Custom abc"));
    assert_eq!(request.headers.len(), 1);

    let result = Request::new("GET", "http://example.com/")
        .unwrap()
        .bearer_auth("bad\ntoken")
        .prepare();
    assert!(matches!(result, Err(RequestError::InvalidHeader(_))));

    // Basic credentials are base64-encoded, so control characters in the
    // username or password cannot break the header value.
    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .basic_auth("bad\ruser", Some("pass"))
        .prepare()
        .unwrap();
    assert!(request
        .header("Authorization")
        .unwrap()
        .starts_with("Basic "));
}

#[test]
fn bodies_and_json() {
    let request = Request::new("POST", "http://example.com/")
        .unwrap()
        .body("hello")
        .prepare()
        .unwrap();
    assert_eq!(request.body, b"hello".to_vec());
    assert_eq!(request.header("Content-Type"), None);

    let request = Request::new("POST", "http://example.com/")
        .unwrap()
        .json_body(&serde_json::json!({"a": 1, "b": "x"}))
        .prepare()
        .unwrap();
    assert_eq!(request.body, br#"{"a":1,"b":"x"}"#.to_vec());
    assert_eq!(request.header("content-type"), Some("application/json"));

    let request = Request::new("POST", "http://example.com/")
        .unwrap()
        .header("content-type", "application/vnd.api+json")
        .json_body(&serde_json::json!([1, 2]))
        .prepare()
        .unwrap();
    assert_eq!(request.body, b"[1,2]".to_vec());
    assert_eq!(
        request.header("Content-Type"),
        Some("application/vnd.api+json")
    );
    assert_eq!(
        request
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            .count(),
        1
    );

    let request = Request::new("POST", "http://example.com/")
        .unwrap()
        .json_body(&serde_json::json!({"a": 1}))
        .header("Content-Type", "text/plain")
        .prepare()
        .unwrap();
    assert_eq!(request.header("Content-Type"), Some("text/plain"));

    let request = Request::new("PUT", "http://example.com/")
        .unwrap()
        .body("first")
        .json_body(&serde_json::json!(true))
        .prepare()
        .unwrap();
    assert_eq!(request.body, b"true".to_vec());
    assert_eq!(request.header("Content-Type"), Some("application/json"));

    let request = Request::new("PUT", "http://example.com/")
        .unwrap()
        .json_body(&serde_json::json!(true))
        .body("raw")
        .prepare()
        .unwrap();
    assert_eq!(request.body, b"raw".to_vec());
    assert_eq!(request.header("Content-Type"), None);

    let request = Request::new("POST", "http://example.com/")
        .unwrap()
        .body(vec![1u8, 2, 3])
        .prepare()
        .unwrap();
    assert_eq!(request.body, vec![1, 2, 3]);

    let request = Request::new("POST", "http://example.com/")
        .unwrap()
        .body(String::from("owned"))
        .prepare()
        .unwrap();
    assert_eq!(request.body, b"owned".to_vec());

    let request = Request::new("POST", "http://example.com/")
        .unwrap()
        .json_body(&serde_json::json!(null))
        .prepare()
        .unwrap();
    assert_eq!(request.body, b"null".to_vec());
    assert_eq!(request.header("Content-Type"), Some("application/json"));
}

#[test]
fn full_prepare_snapshot() {
    let request = Request::new("POST", "http://example.com/api?x=1#frag")
        .unwrap()
        .param("y", "a b")
        .header("X-A", "1")
        .header("X-B", "2")
        .bearer_auth("t")
        .body("hi")
        .prepare()
        .unwrap();
    assert_eq!(request.method, "POST");
    assert_eq!(request.url, "http://example.com/api?x=1&y=a+b#frag");
    assert_eq!(request.body, b"hi".to_vec());
    assert_eq!(
        request.headers,
        vec![
            ("Authorization".to_string(), "Bearer t".to_string()),
            ("X-A".to_string(), "1".to_string()),
            ("X-B".to_string(), "2".to_string()),
        ]
    );
}

#[test]
fn prepared_request_set_header() {
    let mut request = prepared("GET", "http://example.com/");
    request
        .headers
        .push(("X-Test".to_string(), "one".to_string()));
    request
        .headers
        .push(("X-Test".to_string(), "shadow".to_string()));
    assert_eq!(request.header("x-test"), Some("one"));

    request.set_header("x-test", "two");
    assert_eq!(request.header("X-Test"), Some("two"));
    assert_eq!(
        request.headers,
        vec![
            ("X-Test".to_string(), "two".to_string()),
            ("X-Test".to_string(), "shadow".to_string()),
        ]
    );

    request.set_header("X-New", "value");
    assert_eq!(request.header("x-new"), Some("value"));
    assert_eq!(request.headers.len(), 3);

    // Invalid pairs are ignored silently.
    request.set_header("Bad Name", "value");
    request.set_header("", "value");
    request.set_header("X-Other", "bad\r\nvalue");
    request.set_header("X-Other", "null\0value");
    assert_eq!(request.headers.len(), 3);
    assert_eq!(request.header("X-Other"), None);
    assert_eq!(request.header("X-New"), Some("value"));
}

#[test]
fn response_helpers() {
    let response = Response {
        status: 200,
        headers: vec![
            ("Content-Type".to_string(), "application/json".to_string()),
            ("X-Dup".to_string(), "first".to_string()),
            ("x-dup".to_string(), "second".to_string()),
        ],
        body: br#"{"name":"ada","n":2}"#.to_vec(),
        url: "http://example.com/".to_string(),
    };
    assert_eq!(response.header("content-type"), Some("application/json"));
    assert_eq!(response.header("X-DUP"), Some("first"));
    assert_eq!(response.header("missing"), None);
    assert_eq!(response.text(), r#"{"name":"ada","n":2}"#);
    assert!(response.is_success());

    #[derive(Deserialize, PartialEq, Debug)]
    struct Payload {
        name: String,
        n: u32,
    }
    let payload: Payload = response.json().unwrap();
    assert_eq!(
        payload,
        Payload {
            name: "ada".to_string(),
            n: 2,
        }
    );
    let value: serde_json::Value = response.json().unwrap();
    assert_eq!(value["name"], "ada");
    assert_eq!(value["n"], 2);

    for (status, expected) in [
        (199, false),
        (200, true),
        (201, true),
        (204, true),
        (299, true),
        (300, false),
        (404, false),
        (500, false),
    ] {
        assert_eq!(
            Response::new(status, "").is_success(),
            expected,
            "status={status}"
        );
    }

    let lossy = Response::new(200, vec![0xff, b'o', b'k']);
    assert_eq!(lossy.text(), "\u{fffd}ok");
    assert_eq!(lossy.url, "");
    assert!(lossy.headers.is_empty());

    let bad = Response::new(200, "not json");
    assert!(matches!(
        bad.json::<serde_json::Value>(),
        Err(RequestError::Decode(_))
    ));
    let empty = Response::new(204, "");
    assert!(matches!(
        empty.json::<serde_json::Value>(),
        Err(RequestError::Decode(_))
    ));
}

#[test]
fn mock_transport_queue_and_recording() {
    let mut transport = MockTransport::new();
    transport.push(response(200, &[("X-Step", "one")], "first"));
    transport.push(response(201, &[], "second"));
    let request = prepared("GET", "http://example.com/a");

    let first = transport.send(&request).unwrap();
    assert_eq!(first.status, 200);
    assert_eq!(first.text(), "first");
    assert_eq!(first.header("x-step"), Some("one"));

    let second = transport.send(&request).unwrap();
    assert_eq!(second.status, 201);
    assert_eq!(second.body, b"second".to_vec());

    let third = transport.send(&request).unwrap_err();
    assert_eq!(
        third,
        RequestError::Transport("no queued response".to_string())
    );

    let recorded = transport.requests();
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0], request);
    assert_eq!(recorded[2].url, "http://example.com/a");
    assert!(MockTransport::default().requests().is_empty());
}

#[test]
fn mock_transport_handler() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let calls_for_handler = Arc::clone(&calls);
    let transport = MockTransport::with_handler(move |request| {
        calls_for_handler.lock().unwrap().push(request.url.clone());
        if request.header("X-Fail").is_some() {
            return Err(RequestError::Transport("handler failed".to_string()));
        }
        Ok(Response::new(200, format!("echo {}", request.method)))
    });

    let ok_request = Request::new("POST", "http://example.com/echo")
        .unwrap()
        .prepare()
        .unwrap();
    let ok = transport.send(&ok_request).unwrap();
    assert_eq!(ok.text(), "echo POST");

    let mut failing = prepared("GET", "http://example.com/boom");
    failing
        .headers
        .push(("X-Fail".to_string(), "1".to_string()));
    let error = transport.send(&failing).unwrap_err();
    assert_eq!(error, RequestError::Transport("handler failed".to_string()));

    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            "http://example.com/echo".to_string(),
            "http://example.com/boom".to_string(),
        ]
    );
    assert_eq!(transport.requests().len(), 2);
    assert_eq!(transport.requests()[0], ok_request);
}

#[test]
fn error_display_and_traits() {
    fn assert_error_trait<E: std::error::Error + Send + Sync + 'static>() {}
    assert_error_trait::<RequestError>();

    assert_eq!(
        RequestError::MissingSchema.to_string(),
        "URL has no scheme; include http:// or https://"
    );
    assert!(RequestError::InvalidSchema("ftp".to_string())
        .to_string()
        .contains("ftp"));
    assert!(RequestError::InvalidUrl("bad".to_string())
        .to_string()
        .contains("bad"));
    assert!(RequestError::InvalidHeader("bad".to_string())
        .to_string()
        .contains("bad"));
    assert!(RequestError::Transport("down".to_string())
        .to_string()
        .contains("down"));
    assert!(RequestError::TooManyRedirects {
        url: "http://example.com/loop".to_string(),
    }
    .to_string()
    .contains("http://example.com/loop"));
    assert!(RequestError::Decode("invalid".to_string())
        .to_string()
        .contains("invalid"));
    assert_ne!(
        RequestError::MissingSchema,
        RequestError::InvalidSchema("http".to_string())
    );
}

#[test]
fn url_rejects_internal_unicode_whitespace_and_trims_edges() {
    for bad in [
        "http://exa\u{00a0}mple.com/",
        "http://example.com/a\u{00a0}b",
        "http://example.com/a\u{2003}b",
        "http://example.com/a\u{0085}b",
    ] {
        let error = Request::new("GET", bad).unwrap_err();
        assert!(
            matches!(error, RequestError::InvalidUrl(_)),
            "bad={bad:?} error={error:?}"
        );
    }
    let url = Request::new("GET", "\u{00a0}http://example.com/pad\u{2003}")
        .unwrap()
        .prepare()
        .unwrap()
        .url;
    assert_eq!(url, "http://example.com/pad");
}

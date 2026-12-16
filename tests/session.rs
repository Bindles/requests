use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use requests::{
    MockTransport, PreparedRequest, Request, RequestError, Response, Session, Transport,
};

fn prepared(method: &str, url: &str) -> PreparedRequest {
    PreparedRequest {
        method: method.to_string(),
        url: url.to_string(),
        headers: Vec::new(),
        body: Vec::new(),
    }
}

fn prepared_with_header(method: &str, url: &str, name: &str, value: &str) -> PreparedRequest {
    let mut request = prepared(method, url);
    request.headers.push((name.to_string(), value.to_string()));
    request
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

fn recording_session(responses: Vec<Response>) -> (Session, Arc<Mutex<Vec<PreparedRequest>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
    let log_for_handler = Arc::clone(&log);
    let transport = MockTransport::with_handler(move |request| {
        log_for_handler.lock().unwrap().push(request.clone());
        queue
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| RequestError::Transport("test queue empty".to_string()))
    });
    (Session::with_transport(transport), log)
}

fn logged(log: &Arc<Mutex<Vec<PreparedRequest>>>) -> Vec<PreparedRequest> {
    log.lock().unwrap().clone()
}

#[test]
fn session_without_transport_errors() {
    let mut session = Session::new();
    let error = session.get("http://example.com/", &[]).unwrap_err();
    assert!(
        matches!(error, RequestError::Transport(ref message) if message.contains("no transport")),
        "error={error:?}"
    );

    let mut session = Session::default();
    let error = session.post("http://example.com/", "body").unwrap_err();
    assert!(matches!(error, RequestError::Transport(_)));

    let error = session
        .send(prepared("GET", "http://example.com/"))
        .unwrap_err();
    assert!(matches!(error, RequestError::Transport(_)));
}

#[test]
fn session_get_records_request_and_defaults() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let log_for_handler = Arc::clone(&log);
    let transport = MockTransport::with_handler(move |request| {
        log_for_handler.lock().unwrap().push(request.clone());
        Ok(Response {
            status: 200,
            headers: vec![("Content-Type".to_string(), "application/json".to_string())],
            body: br#"{"ok":true}"#.to_vec(),
            url: "http://ignored.example/should-be-overwritten".to_string(),
        })
    });
    let mut session = Session::with_transport(transport)
        .header("X-Api-Key", "secret")
        .header("X-Common", "1")
        .bearer_auth("sess-token");

    let response = session
        .get("http://example.com/items", &[("page", "2")])
        .unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.text(), r#"{"ok":true}"#);
    assert_eq!(response.url, "http://example.com/items?page=2");
    let value: serde_json::Value = response.json().unwrap();
    assert_eq!(value["ok"], true);

    let recorded = logged(&log);
    assert_eq!(recorded.len(), 1);
    let request = &recorded[0];
    assert_eq!(request.method, "GET");
    assert_eq!(request.url, "http://example.com/items?page=2");
    assert!(request.body.is_empty());
    assert_eq!(request.header("authorization"), Some("Bearer sess-token"));
    assert_eq!(request.header("x-api-key"), Some("secret"));
    assert_eq!(request.header("x-common"), Some("1"));
    assert_eq!(
        request.headers,
        vec![
            ("Authorization".to_string(), "Bearer sess-token".to_string()),
            ("X-Api-Key".to_string(), "secret".to_string()),
            ("X-Common".to_string(), "1".to_string()),
        ]
    );
}

#[test]
fn session_post_and_request() {
    let (mut session, log) = recording_session(vec![
        response(201, &[("Location", "/things/1")], "created"),
        response(200, &[], "ok"),
    ]);
    let created = session
        .post("http://example.com/things", "payload")
        .unwrap();
    assert_eq!(created.status, 201);
    assert_eq!(created.text(), "created");
    assert_eq!(created.url, "http://example.com/things");

    let ok = session
        .request(
            "patch",
            "http://example.com/things/1",
            &[("force", "1")],
            Some(b"data".to_vec()),
        )
        .unwrap();
    assert_eq!(ok.status, 200);
    assert_eq!(ok.url, "http://example.com/things/1?force=1");

    let recorded = logged(&log);
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].method, "POST");
    assert_eq!(recorded[0].body, b"payload".to_vec());
    assert_eq!(recorded[0].header("content-type"), None);
    assert_eq!(recorded[1].method, "PATCH");
    assert_eq!(recorded[1].url, "http://example.com/things/1?force=1");
    assert_eq!(recorded[1].body, b"data".to_vec());
}

#[test]
fn session_send_request_overrides_defaults() {
    let (session, log) = recording_session(vec![response(200, &[], "ok")]);
    let mut session = session
        .header("X-Api-Key", "session-key")
        .header("X-Common", "1")
        .bearer_auth("session-token");
    let request = Request::new("POST", "http://example.com/items")
        .unwrap()
        .header("x-api-key", "request-key")
        .header("X-New", "n")
        .bearer_auth("request-token")
        .json_body(&serde_json::json!({"a": 1}));

    let sent = session.send_request(request).unwrap();
    assert_eq!(sent.url, "http://example.com/items");
    let recorded = logged(&log);
    assert_eq!(recorded.len(), 1);
    let request = &recorded[0];
    assert_eq!(request.method, "POST");
    assert_eq!(request.header("X-Api-Key"), Some("request-key"));
    assert_eq!(request.header("X-Common"), Some("1"));
    assert_eq!(request.header("X-New"), Some("n"));
    assert_eq!(
        request.header("Authorization"),
        Some("Bearer request-token")
    );
    assert_eq!(request.header("Content-Type"), Some("application/json"));
    assert_eq!(request.body, br#"{"a":1}"#.to_vec());
    assert_eq!(
        request.headers,
        vec![
            (
                "Authorization".to_string(),
                "Bearer request-token".to_string()
            ),
            ("X-Api-Key".to_string(), "request-key".to_string()),
            ("X-Common".to_string(), "1".to_string()),
            ("X-New".to_string(), "n".to_string()),
            ("Content-Type".to_string(), "application/json".to_string()),
        ]
    );

    // An explicit Authorization header beats per-request auth, which beats the
    // session default.
    let (session, log) = recording_session(vec![response(200, &[], "ok")]);
    let mut session = session.basic_auth("session-user", Some("pw"));
    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .bearer_auth("per-request");
    session.send_request(request).unwrap();
    assert_eq!(
        logged(&log)[0].header("Authorization"),
        Some("Bearer per-request")
    );
    let (session, log) = recording_session(vec![response(200, &[], "ok")]);
    let mut session = session.bearer_auth("session-token");
    let request = Request::new("GET", "http://example.com/")
        .unwrap()
        .header("Authorization", "Explicit value");
    session.send_request(request).unwrap();
    assert_eq!(
        logged(&log)[0].header("Authorization"),
        Some("Explicit value")
    );

    // Session-only basic auth is applied when no request auth is present.
    let (session, log) = recording_session(vec![response(200, &[], "ok")]);
    let mut session = session.basic_auth("user", Some("pass"));
    session.get("http://example.com/", &[]).unwrap();
    assert_eq!(
        logged(&log)[0].header("Authorization"),
        Some("Basic dXNlcjpwYXNz")
    );
}

#[test]
fn session_send_does_not_apply_defaults() {
    let (session, log) = recording_session(vec![response(200, &[], "ok")]);
    let mut session = session.header("X-Default", "1").bearer_auth("tok");
    let request = Request::new("GET", "http://example.com/raw")
        .unwrap()
        .header("X-Own", "yes")
        .prepare()
        .unwrap();
    let response = session.send(request).unwrap();
    assert_eq!(response.url, "http://example.com/raw");
    let recorded = logged(&log);
    assert_eq!(
        recorded[0].headers,
        vec![("X-Own".to_string(), "yes".to_string())]
    );
    assert_eq!(recorded[0].header("X-Default"), None);
    assert_eq!(recorded[0].header("Authorization"), None);
}

#[test]
fn session_send_validates_prepared() {
    let mut session = Session::new();
    assert_eq!(
        session.send(prepared("GET", "example.com")).unwrap_err(),
        RequestError::MissingSchema
    );
    assert_eq!(
        session
            .send(prepared("GET", "ftp://example.com/"))
            .unwrap_err(),
        RequestError::InvalidSchema("ftp".to_string())
    );
    assert!(matches!(
        session
            .send(prepared_with_header(
                "GET",
                "http://example.com/",
                "Bad Name",
                "v"
            ))
            .unwrap_err(),
        RequestError::InvalidHeader(_)
    ));
    assert!(matches!(
        session
            .send(prepared_with_header(
                "GET",
                "http://example.com/",
                "X-Test",
                "a\nb"
            ))
            .unwrap_err(),
        RequestError::InvalidHeader(_)
    ));
}

#[test]
fn session_invalid_default_headers() {
    let mut session = Session::new().header("Bad Name", "v");
    assert!(matches!(
        session.get("http://example.com/", &[]).unwrap_err(),
        RequestError::InvalidHeader(_)
    ));

    let mut session = Session::new().header("X-Test", "bad\r\nvalue");
    assert!(matches!(
        session.get("http://example.com/", &[]).unwrap_err(),
        RequestError::InvalidHeader(_)
    ));

    let mut session = Session::new().bearer_auth("bad\ntoken");
    assert!(matches!(
        session.get("http://example.com/", &[]).unwrap_err(),
        RequestError::InvalidHeader(_)
    ));
}

#[test]
fn redirect_302_post_becomes_get() {
    let (session, log) = recording_session(vec![
        response(302, &[("Location", "/next")], ""),
        response(200, &[], "done"),
    ]);
    let mut session = session.bearer_auth("tok");
    let request = Request::new("POST", "http://example.com/start")
        .unwrap()
        .header("Content-Type", "text/plain")
        .header("X-Keep", "1")
        .body("data");
    let response = session.send_request(request).unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.text(), "done");
    assert_eq!(response.url, "http://example.com/next");

    let recorded = logged(&log);
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].method, "POST");
    assert_eq!(recorded[0].body, b"data".to_vec());
    assert_eq!(recorded[0].header("Content-Type"), Some("text/plain"));
    assert_eq!(recorded[0].header("Authorization"), Some("Bearer tok"));
    assert_eq!(recorded[1].method, "GET");
    assert!(recorded[1].body.is_empty());
    assert_eq!(recorded[1].header("Content-Type"), None);
    assert_eq!(recorded[1].header("X-Keep"), Some("1"));
    assert_eq!(recorded[1].header("Authorization"), Some("Bearer tok"));
    assert_eq!(recorded[1].url, "http://example.com/next");
}

#[test]
fn redirect_307_and_308_preserve_method_and_body() {
    for status in [307u16, 308u16] {
        let (mut session, log) = recording_session(vec![
            response(status, &[("Location", "/next")], ""),
            response(200, &[], "ok"),
        ]);
        let request = Request::new("PUT", "http://example.com/start")
            .unwrap()
            .header("Content-Type", "text/plain")
            .body("payload");
        let response = session.send_request(request).unwrap();
        assert_eq!(response.url, "http://example.com/next");
        let recorded = logged(&log);
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[0].method, "PUT");
        assert_eq!(recorded[1].method, "PUT");
        assert_eq!(recorded[1].body, b"payload".to_vec());
        assert_eq!(recorded[1].header("Content-Type"), Some("text/plain"));
        assert_eq!(recorded[1].url, "http://example.com/next");
    }

    let (mut session, log) = recording_session(vec![
        response(307, &[("Location", "next")], ""),
        response(200, &[], "ok"),
    ]);
    let response = session
        .post("http://example.com/dir/start", "form=1")
        .unwrap();
    assert_eq!(response.url, "http://example.com/dir/next");
    let recorded = logged(&log);
    assert_eq!(recorded[1].method, "POST");
    assert_eq!(recorded[1].body, b"form=1".to_vec());
    assert_eq!(recorded[1].url, "http://example.com/dir/next");
}

#[test]
fn redirect_303_rewrites_any_method_to_get() {
    let (mut session, log) = recording_session(vec![
        response(303, &[("Location", "/done")], ""),
        response(204, &[], ""),
    ]);
    let request = Request::new("DELETE", "http://example.com/item")
        .unwrap()
        .header("Content-Type", "application/json")
        .header("X-Trace", "abc")
        .body("{}");
    let response = session.send_request(request).unwrap();
    assert_eq!(response.status, 204);
    assert_eq!(response.url, "http://example.com/done");
    let recorded = logged(&log);
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[1].method, "GET");
    assert!(recorded[1].body.is_empty());
    assert_eq!(recorded[1].header("Content-Type"), None);
    assert_eq!(recorded[1].header("X-Trace"), Some("abc"));
}

#[test]
fn redirect_301_post_becomes_get_and_get_stays() {
    let (mut session, log) = recording_session(vec![
        response(301, &[("Location", "/new")], ""),
        response(301, &[("Location", "/final")], ""),
        response(200, &[], "ok"),
    ]);
    let response = session.post("http://example.com/old", "form=1").unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.url, "http://example.com/final");
    let recorded = logged(&log);
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0].method, "POST");
    assert_eq!(recorded[0].url, "http://example.com/old");
    assert_eq!(recorded[1].method, "GET");
    assert!(recorded[1].body.is_empty());
    assert_eq!(recorded[1].url, "http://example.com/new");
    assert_eq!(recorded[2].method, "GET");
    assert_eq!(recorded[2].url, "http://example.com/final");
}

#[test]
fn redirect_location_resolution_absolute_scheme_relative_root() {
    let cases = [
        (
            "http://a.example/x/y",
            "https://b.example:8443/z?q=1#f",
            "https://b.example:8443/z?q=1#f",
        ),
        (
            "http://a.example/x",
            "//cdn.example/lib.js",
            "http://cdn.example/lib.js",
        ),
        (
            "https://a.example/x",
            "//cdn.example/lib.js",
            "https://cdn.example/lib.js",
        ),
        (
            "http://a.example/a/b?old=1",
            "/root?new=2",
            "http://a.example/root?new=2",
        ),
        (
            "http://a.example:8080/a/b",
            "/root",
            "http://a.example:8080/root",
        ),
        (
            "http://a.example/a/b",
            "  /spaced  ",
            "http://a.example/spaced",
        ),
    ];
    for (base, location, expected) in cases {
        let (mut session, log) = recording_session(vec![
            response(302, &[("Location", location)], ""),
            response(200, &[], "ok"),
        ]);
        let response = session.get(base, &[]).unwrap();
        assert_eq!(response.url, expected, "location={location}");
        let recorded = logged(&log);
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[1].url, expected, "location={location}");
        assert_eq!(recorded[1].method, "GET");
    }
}

#[test]
fn redirect_location_resolution_relative_and_query() {
    let cases = [
        ("http://a.example/a/b/c", "d", "http://a.example/a/b/d"),
        ("http://a.example/a/b/c", "../d", "http://a.example/a/d"),
        ("http://a.example/a/b/c", "../../d", "http://a.example/d"),
        ("http://a.example/a/b/c", "../../../d", "http://a.example/d"),
        ("http://a.example/a/b/c", "./d", "http://a.example/a/b/d"),
        ("http://a.example/a/b/", "c", "http://a.example/a/b/c"),
        (
            "http://a.example/a/b/c",
            "d?x=1#f",
            "http://a.example/a/b/d?x=1#f",
        ),
        (
            "http://a.example/p?old=1",
            "?new=2",
            "http://a.example/p?new=2",
        ),
        (
            "http://a.example/p?old=1",
            "?new=2#f",
            "http://a.example/p?new=2#f",
        ),
        (
            "http://a.example/p?old=1",
            "#frag",
            "http://a.example/p?old=1#frag",
        ),
    ];
    for (base, location, expected) in cases {
        let (mut session, log) = recording_session(vec![
            response(302, &[("Location", location)], ""),
            response(200, &[], "ok"),
        ]);
        let response = session.get(base, &[]).unwrap();
        assert_eq!(response.url, expected, "base={base} location={location}");
        let recorded = logged(&log);
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[1].url, expected, "base={base} location={location}");
    }
}

#[test]
fn redirect_chain_updates_url_and_follows_hops() {
    let (mut session, log) = recording_session(vec![
        response(301, &[("Location", "/one")], ""),
        response(302, &[("Location", "two")], ""),
        response(307, &[("Location", "/three")], ""),
        response(200, &[], "final"),
    ]);
    let response = session.get("http://example.com/start", &[]).unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.text(), "final");
    assert_eq!(response.url, "http://example.com/three");

    let recorded = logged(&log);
    let urls: Vec<&str> = recorded
        .iter()
        .map(|request| request.url.as_str())
        .collect();
    assert_eq!(
        urls,
        vec![
            "http://example.com/start",
            "http://example.com/one",
            "http://example.com/two",
            "http://example.com/three",
        ]
    );
    for request in &recorded {
        assert_eq!(request.method, "GET");
    }
}

#[test]
fn redirect_too_many() {
    // max_redirects(2): the third redirect response is one too many.
    let (session, log) = recording_session(vec![
        response(302, &[("Location", "/loop")], ""),
        response(302, &[("Location", "/loop")], ""),
        response(302, &[("Location", "/loop")], ""),
        response(200, &[], "never"),
    ]);
    let mut session = session.max_redirects(2);
    let error = session.get("http://example.com/start", &[]).unwrap_err();
    assert_eq!(
        error,
        RequestError::TooManyRedirects {
            url: "http://example.com/loop".to_string(),
        }
    );
    let recorded = logged(&log);
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0].url, "http://example.com/start");
    assert_eq!(recorded[1].url, "http://example.com/loop");
    assert_eq!(recorded[2].url, "http://example.com/loop");

    // max_redirects(0): the first redirect already fails.
    let (session, log) = recording_session(vec![
        response(302, &[("Location", "/next")], ""),
        response(200, &[], "never"),
    ]);
    let mut session = session.max_redirects(0);
    let error = session.get("http://example.com/start", &[]).unwrap_err();
    assert_eq!(
        error,
        RequestError::TooManyRedirects {
            url: "http://example.com/start".to_string(),
        }
    );
    assert_eq!(logged(&log).len(), 1);

    // Default limit is 10: 10 redirects are followed, the 11th fails.
    let mut responses: Vec<Response> = (0..11)
        .map(|_| response(302, &[("Location", "/loop")], ""))
        .collect();
    responses.push(response(200, &[], "done"));
    let (mut session, log) = recording_session(responses);
    let error = session.get("http://example.com/start", &[]).unwrap_err();
    assert_eq!(
        error,
        RequestError::TooManyRedirects {
            url: "http://example.com/loop".to_string(),
        }
    );
    assert_eq!(logged(&log).len(), 11);

    // Raising the limit lets the same chain finish.
    let mut responses: Vec<Response> = (0..11)
        .map(|_| response(302, &[("Location", "/loop")], ""))
        .collect();
    responses.push(response(200, &[], "done"));
    let (session, log) = recording_session(responses);
    let mut session = session.max_redirects(11);
    let response = session.get("http://example.com/start", &[]).unwrap();
    assert_eq!(response.text(), "done");
    assert_eq!(response.url, "http://example.com/loop");
    assert_eq!(logged(&log).len(), 12);
}

#[test]
fn redirect_cross_host_strips_authorization() {
    let cases = [
        ("http://a.example/start", "http://a.example/other", true),
        ("http://a.example/start", "http://b.example/other", false),
        ("http://a.example/start", "https://a.example/other", false),
        (
            "http://a.example/start",
            "http://a.example:8080/other",
            false,
        ),
        ("http://a.example:80/start", "http://a.example/other", true),
        (
            "https://a.example:443/start",
            "https://a.example/other",
            true,
        ),
        ("http://a.example/start", "//b.example/other", false),
    ];
    for (start, location, should_keep) in cases {
        let (session, log) = recording_session(vec![
            response(302, &[("Location", location)], ""),
            response(200, &[], "ok"),
        ]);
        let mut session = session.bearer_auth("secret");
        let response = session.get(start, &[]).unwrap();
        assert_eq!(response.status, 200);
        let recorded = logged(&log);
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[0].header("Authorization"), Some("Bearer secret"));
        assert_eq!(
            recorded[1].header("Authorization"),
            if should_keep {
                Some("Bearer secret")
            } else {
                None
            },
            "start={start} location={location}"
        );
    }
}

#[test]
fn redirect_without_location_is_returned() {
    let (mut session, log) = recording_session(vec![
        response(302, &[], "no location"),
        response(200, &[], "unused"),
    ]);
    let response = session.get("http://example.com/start", &[]).unwrap();
    assert_eq!(response.status, 302);
    assert_eq!(response.text(), "no location");
    assert_eq!(response.url, "http://example.com/start");
    assert_eq!(logged(&log).len(), 1);
}

#[test]
fn redirect_non_redirect_status_with_location_is_not_followed() {
    let (mut session, log) =
        recording_session(vec![response(201, &[("Location", "/created/1")], "made")]);
    let response = session.post("http://example.com/things", "x").unwrap();
    assert_eq!(response.status, 201);
    assert_eq!(response.text(), "made");
    assert_eq!(response.url, "http://example.com/things");
    let recorded = logged(&log);
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].method, "POST");
}

#[test]
fn redirect_invalid_location_errors() {
    let (mut session, _log) = recording_session(vec![response(
        302,
        &[("Location", "ftp://example.com/file")],
        "",
    )]);
    let error = session.get("http://example.com/start", &[]).unwrap_err();
    assert_eq!(error, RequestError::InvalidSchema("ftp".to_string()));

    let (mut session, _log) = recording_session(vec![response(302, &[("Location", "   ")], "")]);
    let error = session.get("http://example.com/start", &[]).unwrap_err();
    assert!(
        matches!(error, RequestError::InvalidUrl(_)),
        "error={error:?}"
    );

    let (mut session, _log) =
        recording_session(vec![response(302, &[("Location", "http:relative")], "")]);
    let error = session.get("http://example.com/start", &[]).unwrap_err();
    assert!(
        matches!(error, RequestError::InvalidUrl(_)),
        "error={error:?}"
    );
}

#[test]
fn transport_errors_propagate() {
    let mut session = Session::with_transport(MockTransport::new());
    let error = session.get("http://example.com/", &[]).unwrap_err();
    assert_eq!(
        error,
        RequestError::Transport("no queued response".to_string())
    );

    struct FailingTransport;
    impl Transport for FailingTransport {
        fn send(&self, _request: &PreparedRequest) -> Result<Response, RequestError> {
            Err(RequestError::Transport("connection refused".to_string()))
        }
    }
    let mut session = Session::with_transport(FailingTransport);
    let error = session.post("http://example.com/", "x").unwrap_err();
    assert_eq!(
        error,
        RequestError::Transport("connection refused".to_string())
    );

    // A transport error in the middle of a redirect chain is returned as is.
    let (mut session, log) = recording_session(vec![response(302, &[("Location", "/next")], "")]);
    let error = session.get("http://example.com/start", &[]).unwrap_err();
    assert_eq!(
        error,
        RequestError::Transport("test queue empty".to_string())
    );
    assert_eq!(logged(&log).len(), 2);
}

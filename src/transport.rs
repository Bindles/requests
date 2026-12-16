//! Transport trait and the in-memory mock transport.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

use crate::error::RequestError;
use crate::request::{PreparedRequest, Response};

/// Anything that can send a [`PreparedRequest`] and return a [`Response`].
pub trait Transport {
    /// Send `request` and return the response.
    ///
    /// # Errors
    ///
    /// Returns a [`RequestError`] (normally [`RequestError::Transport`]) when
    /// the request cannot be sent.
    fn send(&self, request: &PreparedRequest) -> Result<Response, RequestError>;
}

type Handler =
    Box<dyn Fn(&PreparedRequest) -> Result<Response, RequestError> + Send + Sync + 'static>;

/// In-memory transport for tests.
///
/// It records every request it receives, in order. Responses come either from
/// a FIFO queue filled with [`MockTransport::push`] or from a handler closure
/// passed to [`MockTransport::with_handler`] (the handler takes precedence when
/// both are present).
///
/// ```
/// use requests::{MockTransport, Response, Transport};
/// use requests::PreparedRequest;
///
/// let mut transport = MockTransport::new();
/// transport.push(Response::new(200, "ok"));
/// let request = PreparedRequest {
///     method: "GET".to_string(),
///     url: "https://example.com/".to_string(),
///     headers: Vec::new(),
///     body: Vec::new(),
/// };
/// let response = transport.send(&request).unwrap();
/// assert_eq!(response.text(), "ok");
/// assert_eq!(transport.requests().len(), 1);
/// ```
pub struct MockTransport {
    queue: Mutex<VecDeque<Response>>,
    handler: Option<Handler>,
    recorded: Mutex<Vec<PreparedRequest>>,
}

impl MockTransport {
    /// Create an empty mock transport with no queued responses and no handler.
    pub fn new() -> MockTransport {
        MockTransport {
            queue: Mutex::new(VecDeque::new()),
            handler: None,
            recorded: Mutex::new(Vec::new()),
        }
    }

    /// Append a response to the FIFO queue.
    pub fn push(&mut self, response: Response) {
        lock(&self.queue).push_back(response);
    }

    /// Create a mock transport that answers every request with `handler`.
    pub fn with_handler(
        handler: impl Fn(&PreparedRequest) -> Result<Response, RequestError> + Send + Sync + 'static,
    ) -> MockTransport {
        MockTransport {
            queue: Mutex::new(VecDeque::new()),
            handler: Some(Box::new(handler)),
            recorded: Mutex::new(Vec::new()),
        }
    }

    /// Every request received so far, in order.
    pub fn requests(&self) -> Vec<PreparedRequest> {
        lock(&self.recorded).clone()
    }
}

impl Default for MockTransport {
    fn default() -> Self {
        MockTransport::new()
    }
}

impl Transport for MockTransport {
    fn send(&self, request: &PreparedRequest) -> Result<Response, RequestError> {
        lock(&self.recorded).push(request.clone());
        if let Some(handler) = &self.handler {
            return handler(request);
        }
        let mut queue = lock(&self.queue);
        match queue.pop_front() {
            Some(response) => Ok(response),
            None => Err(RequestError::Transport("no queued response".to_string())),
        }
    }
}

/// Lock a mutex, recovering the guard if a previous holder panicked.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

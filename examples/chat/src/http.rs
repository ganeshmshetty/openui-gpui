//! GPUI `HttpClient` adapter backed by `ureq` for loading remote images and assets.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::thread;
use std::time::Duration;

use gpui::Result;
use gpui::http_client::http::{HeaderValue, Method};
use gpui::http_client::{
    AsyncBody, HttpClient, Inner, RedirectPolicy, Request, Response, Url, anyhow,
};

const DEFAULT_USER_AGENT: &str = "openui-gpui-chat/0.1 (GPUI ImageLoader)";
const MAX_IMAGE_BODY_BYTES: u64 = 25 * 1024 * 1024;

/// A synchronous-thread-backed [`HttpClient`] implementation using `ureq`.
///
/// GPUI's default `Application::new()` installs `NullHttpClient`, which rejects
/// every `Resource::Uri` fetch. Installing `UreqHttpClient` enables runtime
/// loading of `http://` and `https://` images across all OpenUI components.
pub struct UreqHttpClient {
    follow_agent: ureq::Agent,
    no_follow_agent: ureq::Agent,
    user_agent: HeaderValue,
}

impl UreqHttpClient {
    /// Creates a new `UreqHttpClient` with sane timeouts, redirect handling,
    /// and a browser-compatible `User-Agent`.
    pub fn new() -> Self {
        let follow_agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(10)
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent(DEFAULT_USER_AGENT)
            .build()
            .into();
        let no_follow_agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent(DEFAULT_USER_AGENT)
            .build()
            .into();
        Self {
            follow_agent,
            no_follow_agent,
            user_agent: HeaderValue::from_static(DEFAULT_USER_AGENT),
        }
    }

    fn agent_for_policy(&self, policy: Option<&RedirectPolicy>) -> ureq::Agent {
        match policy {
            Some(RedirectPolicy::NoFollow) => self.no_follow_agent.clone(),
            Some(RedirectPolicy::FollowLimit(limit)) => ureq::Agent::config_builder()
                .http_status_as_error(false)
                .max_redirects(*limit)
                .max_redirects_will_error(false)
                .timeout_connect(Some(Duration::from_secs(8)))
                .timeout_global(Some(Duration::from_secs(20)))
                .user_agent(DEFAULT_USER_AGENT)
                .build()
                .into(),
            None | Some(RedirectPolicy::FollowAll) => self.follow_agent.clone(),
        }
    }
}

impl Default for UreqHttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpClient for UreqHttpClient {
    fn type_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }

    fn user_agent(&self) -> Option<&HeaderValue> {
        Some(&self.user_agent)
    }

    fn send(
        &self,
        req: Request<AsyncBody>,
    ) -> Pin<Box<dyn Future<Output = Result<Response<AsyncBody>>> + Send + 'static>> {
        let policy = req.extensions().get::<RedirectPolicy>().cloned();
        let agent = self.agent_for_policy(policy.as_ref());
        let (parts, body) = req.into_parts();

        let slot = Arc::new(Mutex::new(FutureSlot {
            result: None,
            waker: None,
        }));
        let worker_slot = Arc::clone(&slot);

        thread::spawn(move || {
            let outcome = execute_request(&agent, &parts, body);
            let waker = {
                let mut guard = worker_slot
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard.result = Some(outcome);
                guard.waker.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        });

        Box::pin(ChannelFuture { slot })
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }
}

struct FutureSlot {
    result: Option<Result<Response<AsyncBody>>>,
    waker: Option<Waker>,
}

struct ChannelFuture {
    slot: Arc<Mutex<FutureSlot>>,
}

impl Future for ChannelFuture {
    type Output = Result<Response<AsyncBody>>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut guard = self
            .slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(result) = guard.result.take() {
            Poll::Ready(result)
        } else {
            guard.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

struct ThreadParkWaker(thread::Thread);

impl Wake for ThreadParkWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn read_async_body_sync(body: AsyncBody) -> Result<Vec<u8>> {
    match body.0 {
        Inner::Empty => Ok(Vec::new()),
        Inner::Bytes(cursor) => Ok(cursor.into_inner().to_vec()),
        Inner::AsyncReader(mut reader) => {
            let waker = Waker::from(Arc::new(ThreadParkWaker(thread::current())));
            let mut cx = Context::from_waker(&waker);
            let mut out = Vec::new();
            let mut chunk = [0_u8; 8192];
            loop {
                match reader.as_mut().poll_read(&mut cx, &mut chunk) {
                    Poll::Ready(Ok(0)) => break Ok(out),
                    Poll::Ready(Ok(n)) => out.extend_from_slice(&chunk[..n]),
                    Poll::Ready(Err(err)) => break Err(err.into()),
                    Poll::Pending => thread::park_timeout(Duration::from_millis(5)),
                }
            }
        }
    }
}

fn execute_request(
    agent: &ureq::Agent,
    parts: &gpui::http_client::http::request::Parts,
    body: AsyncBody,
) -> Result<Response<AsyncBody>> {
    let uri = parts.uri.to_string();
    let method = &parts.method;
    let body_bytes = read_async_body_sync(body)?;

    macro_rules! apply_headers {
        ($builder:expr) => {{
            let mut req = $builder;
            for (name, value) in &parts.headers {
                let lower = name.as_str();
                if lower.eq_ignore_ascii_case("host") || lower.eq_ignore_ascii_case("content-length")
                {
                    continue;
                }
                if let Ok(val_str) = value.to_str() {
                    req = req.header(lower, val_str);
                }
            }
            req
        }};
    }

    let ureq_response = match *method {
        Method::GET => apply_headers!(agent.get(&uri)).call()?,
        Method::HEAD => apply_headers!(agent.head(&uri)).call()?,
        Method::DELETE => apply_headers!(agent.delete(&uri)).call()?,
        Method::POST => apply_headers!(agent.post(&uri)).send(&body_bytes)?,
        Method::PUT => apply_headers!(agent.put(&uri)).send(&body_bytes)?,
        Method::PATCH => apply_headers!(agent.patch(&uri)).send(&body_bytes)?,
        _ => return Err(anyhow!("unsupported HTTP method for UreqHttpClient: {method}")),
    };

    let status = gpui::http_client::StatusCode::from_u16(ureq_response.status().as_u16())?;
    let mut builder = Response::builder().status(status);
    for (name, value) in ureq_response.headers() {
        let lower = name.as_str();
        // `ureq` reads and decodes/decompresses the body below, so drop
        // upstream framing/encoding headers to prevent mismatched metadata.
        if lower.eq_ignore_ascii_case("content-length")
            || lower.eq_ignore_ascii_case("content-encoding")
            || lower.eq_ignore_ascii_case("transfer-encoding")
            || lower.eq_ignore_ascii_case("connection")
        {
            continue;
        }
        if let Ok(val_str) = value.to_str() {
            builder = builder.header(lower, val_str);
        }
    }

    let bytes = if *method == Method::HEAD {
        Vec::new()
    } else {
        let decoded = ureq_response
            .into_body()
            .with_config()
            .limit(MAX_IMAGE_BODY_BYTES)
            .read_to_vec()?;
        builder = builder.header("content-length", decoded.len().to_string());
        decoded
    };

    Ok(builder.body(AsyncBody::from(bytes))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn block_on<F: Future>(fut: F) -> F::Output {
        let mut fut = Box::pin(fut);
        let waker = Waker::from(Arc::new(ThreadParkWaker(thread::current())));
        let mut cx = Context::from_waker(&waker);
        loop {
            match fut.as_mut().poll(&mut cx) {
                Poll::Ready(out) => return out,
                Poll::Pending => thread::park_timeout(Duration::from_millis(5)),
            }
        }
    }

    #[test]
    fn get_fetches_bytes_and_follows_redirect() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let addr = listener.local_addr().expect("local addr");

        let server = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut buf = [0_u8; 1024];
                let n = stream.read(&mut buf).expect("read request");
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.starts_with("GET /redirect ") {
                    let resp = "HTTP/1.1 302 Found\r\nLocation: /asset.png\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    stream.write_all(resp.as_bytes()).expect("write redirect");
                } else if req.starts_with("GET /asset.png ") {
                    let payload = b"\x89PNG\r\n\x1a\nTEST";
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload.len()
                    );
                    stream.write_all(header.as_bytes()).expect("write header");
                    stream.write_all(payload).expect("write body");
                } else {
                    let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnope";
                    stream.write_all(resp.as_bytes()).expect("write 404");
                }
            }
        });

        let client = UreqHttpClient::new();
        let response = block_on(client.get(
            &format!("http://{addr}/redirect"),
            AsyncBody::empty(),
            true,
        ))
        .expect("redirect response");
        assert_eq!(response.status().as_u16(), 200);
        assert!(response.headers().get("connection").is_none());
        assert!(response.headers().get("transfer-encoding").is_none());
        assert_eq!(
            response
                .headers()
                .get("content-length")
                .and_then(|v| v.to_str().ok()),
            Some("12")
        );
        let bytes = read_async_body_sync(response.into_body()).expect("read body");
        assert_eq!(bytes, b"\x89PNG\r\n\x1a\nTEST");

        server.join().expect("server join");
    }

    #[test]
    fn non_success_status_is_returned_without_transport_error() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let addr = listener.local_addr().expect("local addr");

        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buf = [0_u8; 512];
            let _ = stream.read(&mut buf);
            let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found";
            stream.write_all(resp.as_bytes()).expect("write 404");
        });

        let client = UreqHttpClient::new();
        let response = block_on(client.get(
            &format!("http://{addr}/missing.png"),
            AsyncBody::empty(),
            true,
        ))
        .expect("http status should be preserved");
        assert_eq!(response.status().as_u16(), 404);
        let bytes = read_async_body_sync(response.into_body()).expect("read body");
        assert_eq!(bytes, b"not found");

        server.join().expect("server join");
    }
}

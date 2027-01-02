//! One bounded, asynchronous HTTP client per enabled world. Only completion
//! requests and results cross this boundary. There are no actor, world,
//! database or session handles on the I/O thread.
use super::Settings;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Request, Uri,
    body::Bytes,
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue},
};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::{TokioExecutor, TokioTimer},
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    thread,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

const RESPONSE_LIMIT: usize = 65536;
type Http = Client<HttpsConnector<HttpConnector>, Full<Bytes>>;

pub(super) struct Job {
    pub id: u64,
    pub deadline: Instant,
    pub body: Vec<u8>,
}
pub(super) struct Done {
    pub id: u64,
    pub result: Result<Reply, Failure>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    Timeout,
    Provider,
    Schema,
    Truncated,
}
#[derive(Debug, Default, Deserialize)]
pub(super) struct Usage {
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub cost: Option<f64>,
}
#[derive(Debug)]
pub(super) struct Reply {
    pub data: Value,
    pub usage: Usage,
}
pub(super) struct Worker {
    pub jobs: mpsc::Sender<Job>,
    pub done: mpsc::Receiver<Done>,
}
#[derive(Deserialize)]
struct Response {
    choices: Vec<Choice>,
    usage: Option<Usage>,
}
#[derive(Deserialize)]
struct Choice {
    finish_reason: Option<String>,
    message: Message,
}
#[derive(Deserialize)]
struct Message {
    content: String,
}

fn decode(bytes: &[u8]) -> Result<Reply, Failure> {
    let response: Response = serde_json::from_slice(bytes).map_err(|_| Failure::Schema)?;
    let first = response.choices.into_iter().next().ok_or(Failure::Schema)?;
    match first.finish_reason.as_deref() {
        Some("stop") | None => {}
        Some("length") => return Err(Failure::Truncated),
        _ => return Err(Failure::Provider),
    }
    let data: Value = serde_json::from_str(&first.message.content).map_err(|_| Failure::Schema)?;
    if !data.is_object() {
        return Err(Failure::Schema);
    }
    Ok(Reply {
        data,
        usage: response.usage.unwrap_or_default(),
    })
}

async fn post(
    http: Http,
    url: Uri,
    auth: Option<HeaderValue>,
    body: Vec<u8>,
) -> Result<Reply, Failure> {
    let mut req = Request::post(url).header(CONTENT_TYPE, "application/json");
    if let Some(h) = auth {
        req = req.header(AUTHORIZATION, h);
    }
    let res = http
        .request(
            req.body(Full::new(Bytes::from(body)))
                .map_err(|_| Failure::Provider)?,
        )
        .await
        .map_err(|_| Failure::Provider)?;
    if !res.status().is_success() {
        return Err(Failure::Provider);
    }
    let bytes = Limited::new(res.into_body(), RESPONSE_LIMIT)
        .collect()
        .await
        .map_err(|_| Failure::Provider)?
        .to_bytes();
    decode(&bytes)
}

impl Worker {
    pub fn start(settings: &Settings) -> Option<Self> {
        let url = settings.endpoint()?;
        let auth = if let Some(key) = settings.key() {
            let mut h = HeaderValue::from_str(&format!("Bearer {key}")).ok()?;
            h.set_sensitive(true);
            Some(h)
        } else {
            None
        };
        let n = settings.concurrency as usize;
        let (jobs, mut rx) = mpsc::channel::<Job>(n);
        let (tx, done) = mpsc::channel::<Done>(n);
        thread::Builder::new()
            .name("l2-bot-inference".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    // Keep the repository's plain Windows MSVC build. Other
                    // rustls backends require additional native build tools.
                    #[expect(
                        deprecated,
                        reason = "ring is the lightweight rustls provider available in this build"
                    )]
                    let provider = rustls::crypto::ring::default_provider();
                    let Ok(builder) =
                        HttpsConnectorBuilder::new().with_provider_and_webpki_roots(provider)
                    else {
                        return;
                    };
                    let https = builder.https_or_http().enable_http1().build();
                    let http: Http = Client::builder(TokioExecutor::new())
                        .pool_timer(TokioTimer::new())
                        .pool_idle_timeout(Duration::from_secs(30))
                        .pool_max_idle_per_host(n.min(8))
                        .build(https);
                    while let Some(Job { id, deadline, body }) = rx.recv().await {
                        let tx = tx.clone();
                        let client = http.clone();
                        let url = url.clone();
                        let auth = auth.clone();
                        // Outstanding jobs remain in the caller's admission table
                        // until it consumes their results. Dropping that table and
                        // its sender stops the runtime and cancels outstanding I/O.
                        tokio::spawn(async move {
                            let result = if Instant::now() >= deadline {
                                Err(Failure::Timeout)
                            } else {
                                tokio::time::timeout_at(
                                    deadline.into(),
                                    post(client, url, auth, body),
                                )
                                .await
                                .unwrap_or(Err(Failure::Timeout))
                            };
                            let _ = tx.send(Done { id, result }).await;
                        });
                    }
                });
                rt.shutdown_background();
            })
            .ok()?;
        Some(Self { jobs, done })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unreachable_unstructured_or_truncated_responses_are_never_actions() {
        for body in [
            r#"{}"#,
            r#"{"choices":[]}"#,
            r#"{"choices":[{"message":{"content":"foo"}}]}"#,
            r#"{"choices":[{"message":{"content":"[]"}}]}"#,
        ] {
            assert_eq!(decode(body.as_bytes()).unwrap_err(), Failure::Schema);
        }
        assert_eq!(
            decode(br#"{"choices":[{"finish_reason":"length","message":{"content":"{}"}}]}"#)
                .unwrap_err(),
            Failure::Truncated
        );
        let good=decode(br#"{"choices":[{"message":{"content":"{\"action\":\"none\"}"}}],"usage":{"prompt_tokens":31,"completion_tokens":5}}"#).unwrap();
        assert_eq!(good.data["action"], "none");
        assert_eq!(good.usage.prompt_tokens, Some(31));
    }
}

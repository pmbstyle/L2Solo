use super::*;
use crate::config::{open_router::settings, parse_ini};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::mpsc,
    thread::{self, JoinHandle},
};

pub(in crate::game_server::bots) struct Mock {
    pub cfg: Arc<Settings>,
    pub input: mpsc::Receiver<Value>,
    pub output: mpsc::Sender<Value>,
    pub server: JoinHandle<()>,
}
impl Mock {
    pub(in crate::game_server::bots) fn new(calls: usize) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let cfg=Arc::new(settings(&parse_ini(&format!("[AI]\nenabled=true\napiUrl=http://{}/v1/chat/completions\nmodel=chat\npartyRouterModel=router\nmaxConcurrentRequests=1\napiKey=local-test\nstrictSchema=true",listener.local_addr().unwrap()))).unwrap().unwrap());
        let (send, input) = mpsc::channel();
        let (output, receive) = mpsc::channel::<Value>();
        let server = thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            let stop = Instant::now() + Duration::from_secs(15);
            for _ in 0..calls {
                let mut s = loop {
                    match listener.accept() {
                        Ok((s, _)) => break s,
                        Err(e)
                            if e.kind() == std::io::ErrorKind::WouldBlock
                                && Instant::now() < stop =>
                        {
                            thread::sleep(Duration::from_millis(1))
                        }
                        _ => panic!("no completion request"),
                    }
                };
                s.set_nonblocking(false).unwrap();
                s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut rdr = BufReader::new(&s);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert!(rdr.read_line(&mut headers).unwrap() > 0);
                }
                let headers = headers.to_lowercase();
                assert!(headers.starts_with("post /v1/chat/completions http/1.1\r\n"));
                assert!(headers.contains("authorization: bearer local-test\r\n"));
                let n = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap()
                    .parse()
                    .unwrap();
                let mut buf = vec![0; n];
                rdr.read_exact(&mut buf).unwrap();
                send.send(serde_json::from_slice(&buf).unwrap()).unwrap();
                let answer = receive.recv_timeout(Duration::from_secs(5)).unwrap();
                let (status, body) = if let Some(status) = answer["http_status"].as_str() {
                    (status.to_owned(), String::new())
                } else {
                    ("200 OK".into(),json!({"choices":[{"message":{"content":answer.to_string()},"finish_reason":"stop"}],"usage":{"prompt_tokens":52,"completion_tokens":10}}).to_string())
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Self {
            cfg,
            input,
            output,
            server,
        }
    }
    pub(in crate::game_server::bots) fn sent(&self) -> Value {
        self.input.recv_timeout(Duration::from_secs(5)).unwrap()
    }
}

fn request() -> Request {
    Request {
        bot: 100,
        event: "bot_test",
        router: true,
        messages: vec![json!({"role":"user","content":"Hello"})],
        schema: json!({"type":"object","properties":{"route":{"type":"string"}},"required":["route"],"additionalProperties":false}),
        tokens: 200,
    }
}
fn valid(data: &Value) -> bool {
    data["route"].as_str() == Some("none")
}
fn complete(g: &mut Gateway<u32>) -> (u32, Option<Value>) {
    let until = Instant::now() + Duration::from_secs(6);
    loop {
        if let Some((task, data, _)) = g.poll() {
            return (task, data);
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn bounded_client_cannot_block_the_world_and_uses_the_real_budget() {
    let m = Mock::new(6);
    let mut g = Gateway::new(Some(&m.cfg)).unwrap();
    for i in 0..6 {
        g.submit(request(), i, valid).unwrap();
        let req = m.sent();
        assert_eq!(req["model"], "router");
        assert_eq!(req["reasoning_effort"], "none");
        assert_eq!(req["response_format"]["json_schema"]["strict"], true);
        assert!(req.get("provider").is_none());
        assert_eq!(req["max_tokens"], 200);
        assert!(g.poll().is_none());
        assert_eq!(g.active().copied().collect::<Vec<_>>(), vec![i]);
        assert_eq!(g.submit(request(), 40, valid), Err(40));
        m.output.send(json!({"route":"none"})).unwrap();
        assert_eq!(complete(&mut g), (i, Some(json!({"route":"none"}))));
    }
    assert_eq!(g.metrics.success, 6);
    assert_eq!(g.metrics.prompt_tokens, 312);
    assert_eq!(g.metrics.completion_tokens, 60);
    assert_eq!(g.submit(request(), 41, valid), Err(41));
    assert_eq!(g.metrics.pending, 0);
    m.server.join().unwrap();
}

#[test]
fn third_failure_opens_circuit_and_expiry_allows_recovery() {
    let m = Mock::new(4);
    let mut g = Gateway::new(Some(&m.cfg)).unwrap();
    for (i, line) in [
        json!({"http_status":"503 Unavailable"}),
        json!({"http_status":"302 Found"}),
        json!({"route":"attack"}),
    ]
    .into_iter()
    .enumerate()
    {
        g.submit(request(), i as u32, valid).unwrap();
        m.sent();
        m.output.send(line).unwrap();
        assert_eq!(complete(&mut g), (i as u32, None));
    }
    assert_eq!(g.metrics.provider_errors, 2);
    assert_eq!(g.metrics.schema_errors, 1);
    assert_eq!(g.submit(request(), 4, valid), Err(4));
    assert_eq!(g.metrics.circuit_rejected, 1);
    g.circuits[0].blocked = Some(Instant::now());
    g.submit(request(), 5, valid).unwrap();
    m.sent();
    m.output.send(json!({"route":"none"})).unwrap();
    assert_eq!(complete(&mut g).0, 5);
    assert_eq!(g.metrics.success, 1);
    m.server.join().unwrap();
}

#[test]
fn timeouts_release_the_slot_and_late_answers_are_discarded() {
    let m = Mock::new(2);
    let mut g = Gateway::new(Some(&m.cfg)).unwrap();
    g.timeout = Duration::from_millis(600);
    g.submit(request(), 7, valid).unwrap();
    m.sent();
    assert_eq!(complete(&mut g), (7, None));
    assert_eq!(g.metrics.timeouts, 1);
    m.output.send(json!({"route":"late"})).unwrap();
    g.timeout = TIMEOUT;
    g.submit(request(), 8, valid).unwrap();
    m.sent();
    m.output.send(json!({"route":"none"})).unwrap();
    assert_eq!(complete(&mut g), (8, Some(json!({"route":"none"}))));
    m.server.join().unwrap();
}

#[test]
fn remote_wire_and_limits() {
    let cfg=settings(&parse_ini("[OpenRouter]\nenabled=true\nmodel=remote\napiKey=secret\nreasoningEffort=low\nproviderOrder=Alpha, Beta\nallowFallbacks=false\nproviderSort=price\ntemperature=0.5")).unwrap().unwrap();
    let mut r = request();
    let body: Value = serde_json::from_slice(&r.encode(&cfg).unwrap().0).unwrap();
    assert_eq!(body["max_completion_tokens"], 200);
    assert_eq!(body["reasoning"]["effort"], "low");
    assert_eq!(body["provider"]["order"], json!(["Alpha", "Beta"]));
    assert_eq!(body["provider"]["allow_fallbacks"], false);
    assert_eq!(body["temperature"], 0.5);
    assert!(!body.to_string().contains("secret"));
    r.tokens = 1201;
    assert!(r.encode(&cfg).is_none());
    r.tokens = 50;
    r.messages = vec![json!("a".repeat(21000))];
    assert!(r.encode(&cfg).is_none());
}

#[test]
fn failed_title_batches_do_not_open_the_chat_circuit_or_consume_an_extra_attempt() {
    let m = Mock::new(4);
    let mut g = Gateway::new(Some(&m.cfg)).unwrap();
    for i in 1..=3u32 {
        let mut r = request();
        r.bot = i64::from(i);
        r.event = "clan_titles";
        g.submit(r, i, valid).unwrap();
        assert!(!g.background_room());
        m.sent();
        m.output
            .send(json!({"http_status":"503 Unavailable"}))
            .unwrap();
        assert_eq!(complete(&mut g), (i, None));
    }
    assert!(g.background_room());
    let mut r = request();
    r.event = "clan_titles";
    assert_eq!(g.submit(r, 4, valid), Err(4));
    g.submit(request(), 5, valid).unwrap();
    m.sent();
    m.output.send(json!({"route":"none"})).unwrap();
    assert!(complete(&mut g).1.is_some());
    assert_eq!(g.metrics.admitted, 4);
    assert_eq!(g.metrics.circuit_rejected, 1);
    m.server.join().unwrap();
}

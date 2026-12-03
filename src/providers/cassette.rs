//! Recorded answers of the real AI services, played back in tests.
//!
//! A recording is what one service really sent, byte for byte, for one request. Tests play it from a
//! server on this machine, so how an answer is read is tested against the real thing, with no key and
//! no cost. Recording makes real calls, so it is done on purpose, by a person, never by a test run:
//!
//!   COOKIE_RECORD=1 cargo test --lib record_the_services -- --ignored
//!
//! (with the services' keys in the environment). No key is written: request headers are not kept, and
//! a recording that holds anything shaped like a secret is refused.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{message::Message, provider::{ModelRequest, ModelResponse, Provider}, tool::{Effect, ToolSpec}};

#[derive(Debug, Serialize, Deserialize)]
struct Cassette {
    service: String,
    model: String,
    case: String,
    status: u16,
    content_type: String,
    body: String,
}

fn folder() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cassettes")
}

fn weather() -> ToolSpec {
    let t = crate::tool::tool("weather", "The weather in a town.", json!({"type": "object", "properties": {"town": {"type": "string"}}, "required": ["town"]}), Effect::Read, |_: Value| async move { Ok(String::new()) });
    crate::tool::Tool::spec(&t).clone()
}

fn asked(case: &str) -> Message {
    Message::user(match case {
        "tool" => "What is the weather in Riga? Use the tool.",
        _ => "Say hello in one short sentence.",
    })
}

async fn ask(p: &dyn Provider, model: &str, case: &str) -> crate::error::Result<ModelResponse> {
    let (messages, spec) = ([asked(case)], weather());
    let tools = if case == "tool" { vec![&spec] } else { Vec::new() };
    p.stream(ModelRequest { model, system: "You are brief.", messages: &messages, tools, ..Default::default() }, &mut |_| {}).await
}

fn provider(service: &str, base: &str) -> Box<dyn Provider> {
    match service {
        "anthropic" => Box::new(super::anthropic::AnthropicProvider::new("test".into()).at(base)),
        "gemini" => Box::new(super::gemini::GeminiProvider::new("test".into()).base_url(base)),
        _ => Box::new(super::openai::OpenAiProvider::new(base, Some("test".into()))),
    }
}

/// A server that answers every request with this recording.
async fn play(c: &Cassette) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let answer = format!("HTTP/1.1 {} X\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", c.status, c.content_type, c.body.len(), c.body);
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let answer = answer.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 64 * 1024];
                let _ = s.read(&mut buf).await;
                let _ = s.write_all(answer.as_bytes()).await;
                let _ = s.shutdown().await;
            });
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn every_recording_reads_as_it_should() {
    let files: Vec<_> = std::fs::read_dir(folder()).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).collect();
    // Set where recordings are expected, so losing them fails instead of passing quietly.
    if std::env::var("COOKIE_CASSETTES").as_deref() == Ok("required") {
        assert!(!files.is_empty(), "no recordings in {}", folder().display());
    }
    for f in files {
        let c: Cassette = serde_json::from_slice(&std::fs::read(f.path()).unwrap()).unwrap();
        let p = provider(&c.service, &play(&c).await);
        let r = ask(p.as_ref(), &c.model, &c.case).await;
        let what = f.file_name();
        match c.case.as_str() {
            "refused" => assert!(r.is_err(), "{what:?}"),
            "tool" => {
                let m = Message::assistant(r.unwrap_or_else(|e| panic!("{what:?}: {e}")).content);
                let calls: Vec<_> = m.tool_calls().collect();
                assert!(calls.len() == 1 && calls[0].1 == "weather" && calls[0].2["town"].is_string(), "{what:?}");
            }
            _ => {
                let r = r.unwrap_or_else(|e| panic!("{what:?}: {e}"));
                assert!(r.usage.output_tokens > 0, "{what:?}: what it cost is read");
                assert!(!Message::assistant(r.content).text().trim().is_empty(), "{what:?}");
            }
        }
    }
}

/// Makes real calls that cost a little. Only by hand, with `COOKIE_RECORD=1`.
#[tokio::test]
#[ignore = "records real services"]
async fn record_the_services() {
    if std::env::var("COOKIE_RECORD").as_deref() != Ok("1") {
        return;
    }
    let key = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let model = |k: &str, usual: &str| std::env::var(k).unwrap_or_else(|_| usual.to_string());
    let mut services = Vec::new();
    if let Some(k) = key("ANTHROPIC_API_KEY") {
        services.push(("anthropic", "https://api.anthropic.com", model("COOKIE_RECORD_ANTHROPIC", "claude-haiku-5-5"), vec![("x-api-key", k), ("anthropic-version", "2023-06-01".into())]));
    }
    if let Some(k) = key("OPENAI_API_KEY") {
        services.push(("openai", "https://api.openai.com/v1", model("COOKIE_RECORD_OPENAI", "gpt-5-mini"), vec![("authorization", format!("Bearer {k}"))]));
    }
    if let Some(k) = key("GEMINI_API_KEY") {
        services.push(("gemini", "https://generativelanguage.googleapis.com/v1beta", model("COOKIE_RECORD_GEMINI", "gemini-2.5-flash"), vec![("x-goog-api-key", k)]));
    }
    std::fs::create_dir_all(folder()).unwrap();
    for (service, real, model, headers) in services {
        for case in ["text", "tool"] {
            let (tx, mut rx) = tokio::sync::mpsc::channel(1);
            let base = through(real, headers.clone(), tx).await;
            let _ = ask(provider(service, &base).as_ref(), &model, case).await;
            let Some((status, content_type, body)) = rx.recv().await else { panic!("{service}: nothing came back") };
            assert_eq!(status, 200, "{service}: {body}");
            assert_eq!(crate::redact::secrets(&body), body, "{service}: the answer holds something like a secret");
            let c = Cassette { service: service.into(), model: model.clone(), case: case.into(), status, content_type, body };
            std::fs::write(folder().join(format!("{service}-{case}.json")), serde_json::to_vec_pretty(&c).unwrap()).unwrap();
        }
    }
}

/// Passes one request to the real service with its real key, and what came back to `tx`.
async fn through(real: &'static str, headers: Vec<(&'static str, String)>, tx: tokio::sync::mpsc::Sender<(u16, String, String)>) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut all = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        let (path, body) = loop {
            let n = s.read(&mut buf).await.unwrap();
            all.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&all).into_owned();
            let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
            let want: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse().ok())).unwrap_or(0);
            if body.len() >= want || n == 0 {
                break (head.split_whitespace().nth(1).unwrap_or("/").to_string(), body.to_string());
            }
        };
        let mut req = reqwest::Client::new().post(format!("{real}{path}")).header("content-type", "application/json").body(body);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let r = req.send().await.unwrap();
        let (status, kind) = (r.status().as_u16(), r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string());
        let body = r.text().await.unwrap();
        let _ = s.write_all(format!("HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
        let _ = tx.send((status, kind, body)).await;
    });
    format!("http://{addr}")
}

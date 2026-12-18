//! Test harness only (not part of the website): runs the real Rust UI natively and serves
//! web/ plus a stand-in pkg/sweep.js that forwards calls over HTTP. Lets you click through
//! the app in a browser without a wasm toolchain:  cargo run --example devserver
use seep::ui::Ui;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

const SHIM: &str = r#"
function call(op, a = '', b = '') {
  const x = new XMLHttpRequest(); x.open('POST', '/api', false);
  x.send(JSON.stringify([op, a, b])); return x.responseText;
}
export default async function init() {}
export class App {
  render() { return call('render'); }
  act(a, b) { call('act', a, b); }
  needs_cpu() { return call('needs_cpu') === 'true'; }
  cpu_delay() { return 150; }
  cpu_step() { call('cpu_step'); }
}
"#;

fn main() {
    let port = std::env::args().nth(1).unwrap_or_else(|| "8080".into());
    let l = TcpListener::bind(format!("127.0.0.1:{}", port)).unwrap();
    let mut ui = Ui::new();
    println!("http://127.0.0.1:{}", port);
    for s in l.incoming() {
        let Ok(mut s) = s else { continue };
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut line = String::new();
        if r.read_line(&mut line).is_err() {
            continue;
        }
        let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
        let mut len = 0;
        loop {
            let mut h = String::new();
            if r.read_line(&mut h).is_err() || h == "\r\n" || h.is_empty() {
                break;
            }
            if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0u8; len];
        let _ = r.read_exact(&mut body);
        let (ctype, data): (&str, Vec<u8>) = if path == "/api" {
            let v: Vec<String> = serde_json::from_slice(&body).unwrap_or_default();
            let op = v.first().map(|s| s.as_str()).unwrap_or("");
            let out = match op {
                "render" => ui.render(),
                "act" => {
                    ui.act(&v[1], &v[2]);
                    String::new()
                }
                "needs_cpu" => ui.needs_cpu().to_string(),
                "cpu_step" => {
                    ui.cpu_step();
                    String::new()
                }
                "reload" => {
                    ui = Ui::new();
                    String::new()
                }
                _ => String::new(),
            };
            ("text/plain", out.into_bytes())
        } else if path == "/pkg/sweep.js" {
            ("text/javascript", SHIM.as_bytes().to_vec())
        } else {
            let p = if path == "/" { "/index.html".to_string() } else { path.clone() };
            let file = format!("web{}", p.split('?').next().unwrap());
            let ct = if file.ends_with(".css") { "text/css" } else { "text/html" };
            (ct, std::fs::read(file).unwrap_or_default())
        };
        let _ = write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Type: {}; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            ctype,
            data.len()
        );
        let _ = s.write_all(&data);
    }
}

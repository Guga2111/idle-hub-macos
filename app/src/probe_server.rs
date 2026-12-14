use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::json;

use crate::telemetry::{TelemetryPayload, TelemetryStore};

pub const HTTP_ONLY_COOKIE_NAME: &str = "idle_hub_httponly";
pub const CLIENT_COOKIE_NAME: &str = "idle_hub_client";

pub struct ProbeServer {
    addr: SocketAddr,
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl ProbeServer {
    pub fn start(port: u16, telemetry: Arc<TelemetryStore>) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let addr = listener.local_addr()?;
        let stop_flag = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop_flag);

        let handle = thread::Builder::new()
            .name("idle-hub-probe-http".into())
            .spawn(move || {
                for incoming in listener.incoming() {
                    if thread_stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(stream) = incoming {
                        let store = Arc::clone(&telemetry);
                        let _ = thread::Builder::new()
                            .name("idle-hub-probe-conn".into())
                            .spawn(move || {
                                let _ = handle_connection(stream, &store);
                            });
                    }
                }
            })?;

        Ok(Self {
            addr,
            stop_flag,
            handle: Some(handle),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.addr.port())
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        // Conexão local mínima para desbloquear `accept()` sem polling periódico.
        let woke = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200)).is_ok();
        if let Some(handle) = self.handle.take() {
            if woke {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for ProbeServer {
    fn drop(&mut self) {
        self.stop();
    }
}

struct HttpRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn handle_connection(mut stream: TcpStream, telemetry: &TelemetryStore) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;

    let Some(req) = read_http_request(&mut stream)? else {
        return Ok(());
    };

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") => {
            let html = render_probe_html(telemetry.boot_id());
            write_response(
                &mut stream,
                "200 OK",
                "text/html; charset=utf-8",
                &[],
                html.as_bytes(),
            )
        }
        ("POST", "/api/cookie") => {
            let slot = req.query.get("slot").cloned().unwrap_or_default();
            let token = req.query.get("token").cloned().unwrap_or_default();
            if slot.is_empty() || token.is_empty() {
                let body =
                    json!({ "ok": false, "error": "slot e token são obrigatórios" }).to_string();
                return write_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json; charset=utf-8",
                    &[],
                    body.as_bytes(),
                );
            }
            let cookie_val = format!("{slot}:{token}");
            let set_http_only = format!(
                "Set-Cookie: {HTTP_ONLY_COOKIE_NAME}={cookie_val}; Path=/; Max-Age=604800; HttpOnly; SameSite=Lax"
            );
            let set_client = format!(
                "Set-Cookie: {CLIENT_COOKIE_NAME}={cookie_val}; Path=/; Max-Age=604800; SameSite=Lax"
            );
            let body = json!({
                "ok": true,
                "slot": slot,
                "cookie_set": cookie_val
            })
            .to_string();
            write_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                &[set_http_only, set_client],
                body.as_bytes(),
            )
        }
        ("POST", "/api/telemetry") => {
            let cookies =
                parse_cookies(req.headers.get("cookie").map(String::as_str).unwrap_or(""));
            let http_only_cookie = cookies.get(HTTP_ONLY_COOKIE_NAME).cloned();
            let client_cookie = cookies.get(CLIENT_COOKIE_NAME).cloned();

            match serde_json::from_slice::<TelemetryPayload>(&req.body) {
                Ok(payload) => {
                    telemetry.record(payload, http_only_cookie.clone(), client_cookie.clone());
                    let body = json!({
                        "ok": true,
                        "server_http_only_cookie": http_only_cookie,
                        "server_client_cookie": client_cookie
                    })
                    .to_string();
                    write_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        &[],
                        body.as_bytes(),
                    )
                }
                Err(err) => {
                    let body = json!({ "ok": false, "error": err.to_string() }).to_string();
                    write_response(
                        &mut stream,
                        "400 Bad Request",
                        "application/json; charset=utf-8",
                        &[],
                        body.as_bytes(),
                    )
                }
            }
        }
        ("GET", "/health") => {
            let body = json!({ "ok": true, "boot_id": telemetry.boot_id() }).to_string();
            write_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                &[],
                body.as_bytes(),
            )
        }
        _ => write_response(
            &mut stream,
            "404 Not Found",
            "text/plain; charset=utf-8",
            &[],
            b"Not Found",
        ),
    }
}

fn read_http_request(stream: &mut TcpStream) -> io::Result<Option<HttpRequest>> {
    let mut buffer = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];

    let header_end = loop {
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(None),
            Ok(n) => {
                buffer.extend_from_slice(&chunk[..n]);
                if let Some(pos) = find_header_end(&buffer) {
                    break pos;
                }
                if buffer.len() > 64 * 1024 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "cabeçalho HTTP excedeu o limite",
                    ));
                }
            }
            Err(err)
                if err.kind() == io::ErrorKind::WouldBlock
                    || err.kind() == io::ErrorKind::TimedOut =>
            {
                return Ok(None);
            }
            Err(err) => return Err(err),
        }
    };

    let header_str = String::from_utf8_lossy(&buffer[..header_end]);
    let mut lines = header_str.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/");

    let (path, query) = split_path_and_query(target);

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }

    let content_length: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);

    let body_start = header_end + 4;
    let mut body = buffer[body_start..].to_vec();
    while body.len() < content_length {
        let to_read = (content_length - body.len()).min(chunk.len());
        let n = stream.read(&mut chunk[..to_read])?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);

    Ok(Some(HttpRequest {
        method,
        path,
        query,
        headers,
        body,
    }))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|window| window == b"\r\n\r\n")
}

fn split_path_and_query(target: &str) -> (String, HashMap<String, String>) {
    let Some((path, raw_query)) = target.split_once('?') else {
        return (target.to_string(), HashMap::new());
    };

    let mut query = HashMap::new();
    for pair in raw_query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        query.insert(percent_decode(k), percent_decode(v));
    }
    (path.to_string(), query)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'%' && idx + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[idx + 1..idx + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    idx += 3;
                    continue;
                }
            }
        } else if bytes[idx] == b'+' {
            out.push(b' ');
            idx += 1;
            continue;
        }
        out.push(bytes[idx]);
        idx += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_cookies(header: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for part in header.split(';') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    map
}

fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    extra_headers: &[String],
    body: &[u8],
) -> io::Result<()> {
    let mut response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    for header in extra_headers {
        response.push_str(header);
        response.push_str("\r\n");
    }
    response.push_str("\r\n");
    stream.write_all(response.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn render_probe_html(boot_id: &str) -> String {
    PROBE_HTML_TEMPLATE.replace("__BOOT_ID__", boot_id)
}

const PROBE_HTML_TEMPLATE: &str = r###"<!doctype html>
<html lang="pt-BR">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>Idle Hub — Sonda WebKit</title>
  <style>
    :root { color-scheme: dark; }
    body {
      margin: 0;
      padding: 16px;
      font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif;
      background: #10141b;
      color: #e6edf3;
    }
    .card {
      background: #171d27;
      border: 1px solid #2b3545;
      border-radius: 10px;
      padding: 14px;
      margin-bottom: 12px;
    }
    h1 { margin: 0 0 8px 0; font-size: 16px; }
    .grid {
      display: grid;
      grid-template-columns: repeat(2, minmax(0, 1fr));
      gap: 8px;
      font-family: "SF Mono", ui-monospace, monospace;
      font-size: 12px;
    }
    .kv { background: #0f141c; border-radius: 6px; padding: 8px; }
    .k { color: #8b9bb4; display: block; margin-bottom: 2px; }
    .v { color: #6ee7b7; word-break: break-all; }
    canvas { display: none; width: 100%; height: 84px; border-radius: 8px; background: #0a0e14; margin-top: 8px; }
    canvas.active { display: block; }
  </style>
</head>
<body>
  <div class="card">
    <h1 id="title">Sonda de Isolamento WebKit</h1>
    <div class="grid" id="metrics"></div>
    <canvas id="gameCanvas" width="320" height="84"></canvas>
  </div>

  <script>
  (function () {
    const BOOT_ID = "__BOOT_ID__";
    const params = new URLSearchParams(window.location.search);
    const slotId = params.get("slot") || "conta-desconhecida";
    const expectedToken = params.get("token") || "";
    const seedMode = params.get("seed") !== "0";
    const workload = params.get("workload") || "standard";

    document.getElementById("title").textContent =
      `Perfil ${slotId} (${seedMode ? "seed" : "verify-only"} · ${workload})`;

    const DB_NAME = "idle_hub_probe_db";
    const STORE_NAME = "account_state";

    let intervalTicks = 0;
    let workerTicks = 0;
    let rafTicks = 0;
    let lastIntervalAt = performance.now();
    let recentIntervalMs = 0;
    let maxIntervalMs = 0;
    let recentWorkerMs = 0;
    let idbState = { account: null, token: null, bootOrigin: null, ticks: 0 };
    let serverHttpOnlyEcho = null;

    function openDb() {
      return new Promise((resolve, reject) => {
        const req = indexedDB.open(DB_NAME, 1);
        req.onupgradeneeded = () => {
          const db = req.result;
          if (!db.objectStoreNames.contains(STORE_NAME)) {
            db.createObjectStore(STORE_NAME, { keyPath: "id" });
          }
        };
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
      });
    }

    async function readIdb() {
      const db = await openDb();
      return new Promise((resolve, reject) => {
        const tx = db.transaction(STORE_NAME, "readonly");
        const req = tx.objectStore(STORE_NAME).get("profile");
        req.onsuccess = () => {
          db.close();
          resolve(req.result || null);
        };
        req.onerror = () => {
          db.close();
          reject(req.error);
        };
      });
    }

    async function writeIdb(record) {
      const db = await openDb();
      return new Promise((resolve, reject) => {
        const tx = db.transaction(STORE_NAME, "readwrite");
        tx.objectStore(STORE_NAME).put(record);
        tx.oncomplete = () => {
          db.close();
          resolve();
        };
        tx.onerror = () => {
          db.close();
          reject(tx.error);
        };
      });
    }

    async function bootstrapStorage() {
      if (seedMode && expectedToken) {
        if (!localStorage.getItem("idle_hub_account")) {
          localStorage.setItem("idle_hub_account", slotId);
          localStorage.setItem("idle_hub_token", expectedToken);
          localStorage.setItem("idle_hub_boot_origin", BOOT_ID);
          localStorage.setItem("idle_hub_ticks", "0");
        }
        const existing = await readIdb();
        if (!existing) {
          await writeIdb({
            id: "profile",
            account: slotId,
            token: expectedToken,
            bootOrigin: BOOT_ID,
            ticks: 0
          });
        }
        await fetch(
          `/api/cookie?slot=${encodeURIComponent(slotId)}&token=${encodeURIComponent(expectedToken)}`,
          { method: "POST", credentials: "same-origin" }
        );
      }
      const loaded = await readIdb();
      if (loaded) {
        idbState = {
          account: loaded.account || null,
          token: loaded.token || null,
          bootOrigin: loaded.bootOrigin || null,
          ticks: Number(loaded.ticks || 0)
        };
      }
    }

    function startWorker() {
      try {
        const src = `
          let ticks = 0;
          let last = Date.now();
          setInterval(() => {
            const now = Date.now();
            const dt = now - last;
            last = now;
            ticks += 1;
            postMessage({ ticks, dt });
          }, 1000);
        `;
        const blob = new Blob([src], { type: "application/javascript" });
        const worker = new Worker(URL.createObjectURL(blob));
        worker.onmessage = (ev) => {
          workerTicks = ev.data.ticks;
          recentWorkerMs = ev.data.dt;
        };
      } catch (_err) {
        // Fallback silencioso caso o Web Worker seja restringido
      }
    }

    const canvas = document.getElementById("gameCanvas");
    const ctx = canvas.getContext("2d");
    if (workload === "canvas") {
      canvas.classList.add("active");
    }

    function onFrame(now) {
      rafTicks += 1;
      if (workload === "canvas" && ctx) {
        const w = canvas.width;
        const h = canvas.height;
        ctx.fillStyle = "#0a0e14";
        ctx.fillRect(0, 0, w, h);
        const x = ((now * 0.08) % (w - 30)) + 15;
        ctx.fillStyle = "#34d399";
        ctx.beginPath();
        ctx.arc(x, h / 2, 12, 0, Math.PI * 2);
        ctx.fill();
      }
      requestAnimationFrame(onFrame);
    }

    function renderUi() {
      const items = [
        ["Origin", window.location.origin],
        ["Visibility", `${document.visibilityState} (hidden=${document.hidden})`],
        ["document.cookie", document.cookie || "(vazio)"],
        ["HttpOnly echo", serverHttpOnlyEcho || "(aguardando)"],
        ["localStorage", `${localStorage.getItem("idle_hub_account")}:${localStorage.getItem("idle_hub_token")} [boot=${localStorage.getItem("idle_hub_boot_origin")}]`],
        ["IndexedDB", `${idbState.account}:${idbState.token} [boot=${idbState.bootOrigin}]`],
        ["setInterval (1s)", `ticks=${intervalTicks} dt=${Math.round(recentIntervalMs)}ms max=${Math.round(maxIntervalMs)}ms`],
        ["Worker / rAF", `worker=${workerTicks} (${Math.round(recentWorkerMs)}ms) · raf=${rafTicks}`]
      ];
      document.getElementById("metrics").innerHTML = items
        .map(([k, v]) => `<div class="kv"><span class="k">${k}</span><span class="v">${v}</span></div>`)
        .join("");
    }

    async function sendTelemetry() {
      const lsTicks = Number(localStorage.getItem("idle_hub_ticks") || "0");
      const payload = {
        slot_id: slotId,
        seed_mode: seedMode,
        document_cookie: document.cookie || "",
        local_storage_account: localStorage.getItem("idle_hub_account"),
        local_storage_token: localStorage.getItem("idle_hub_token"),
        local_storage_boot_origin: localStorage.getItem("idle_hub_boot_origin"),
        local_storage_ticks: lsTicks,
        indexed_db_account: idbState.account,
        indexed_db_token: idbState.token,
        indexed_db_boot_origin: idbState.bootOrigin,
        indexed_db_ticks: idbState.ticks,
        interval_ticks: intervalTicks,
        worker_ticks: workerTicks,
        raf_ticks: rafTicks,
        recent_interval_ms: recentIntervalMs,
        max_interval_ms: maxIntervalMs,
        recent_worker_ms: recentWorkerMs,
        visibility_state: document.visibilityState,
        document_hidden: document.hidden,
        page_timestamp_ms: Date.now()
      };
      try {
        const resp = await fetch("/api/telemetry", {
          method: "POST",
          credentials: "same-origin",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(payload)
        });
        if (resp.ok) {
          const data = await resp.json();
          serverHttpOnlyEcho = data.server_http_only_cookie || null;
        }
      } catch (_err) {
        // Ignora erro transitório no encerramento do servidor
      }
      renderUi();
    }

    bootstrapStorage().then(() => {
      startWorker();
      requestAnimationFrame(onFrame);

      setInterval(async () => {
        const now = performance.now();
        recentIntervalMs = now - lastIntervalAt;
        if (recentIntervalMs > maxIntervalMs) {
          maxIntervalMs = recentIntervalMs;
        }
        lastIntervalAt = now;
        intervalTicks += 1;

        if (seedMode && localStorage.getItem("idle_hub_account")) {
          const nextTicks = Number(localStorage.getItem("idle_hub_ticks") || "0") + 1;
          localStorage.setItem("idle_hub_ticks", String(nextTicks));
          if (idbState.account && intervalTicks % 3 === 0) {
            idbState.ticks = nextTicks;
            await writeIdb({
              id: "profile",
              account: idbState.account,
              token: idbState.token,
              bootOrigin: idbState.bootOrigin,
              ticks: idbState.ticks
            });
          }
        }
        renderUi();
      }, 1000);

      sendTelemetry();
      setInterval(sendTelemetry, 2000);
    });
  })();
  </script>
</body>
</html>
"###;

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    use uuid::Uuid;

    use super::*;
    use crate::profile::AccountProfile;

    fn send_raw_http(addr: SocketAddr, request: &str) -> String {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn parses_cookie_headers_accurately() {
        let parsed =
            parse_cookies("idle_hub_httponly=conta-1:tok-1; idle_hub_client=conta-1:tok-1");
        assert_eq!(
            parsed.get(HTTP_ONLY_COOKIE_NAME).map(String::as_str),
            Some("conta-1:tok-1")
        );
        assert_eq!(
            parsed.get(CLIENT_COOKIE_NAME).map(String::as_str),
            Some("conta-1:tok-1")
        );
    }

    #[test]
    fn serves_probe_page_sets_cookies_and_records_telemetry() {
        let profile = AccountProfile {
            slot_index: 0,
            id: "conta-1".into(),
            label: "Conta 1".into(),
            data_store_uuid: Uuid::new_v4(),
            expected_token: "tok-1-abc".into(),
        };
        let store = TelemetryStore::new("boot-test".into(), vec![profile.clone()]);
        let mut server = ProbeServer::start(0, Arc::clone(&store)).unwrap();
        let addr = server.addr();

        let page_resp = send_raw_http(
            addr,
            "GET /?slot=conta-1&token=tok-1-abc HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        );
        assert!(page_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(page_resp.contains("boot-test"));

        let cookie_resp = send_raw_http(
            addr,
            "POST /api/cookie?slot=conta-1&token=tok-1-abc HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(cookie_resp.contains("Set-Cookie: idle_hub_httponly=conta-1:tok-1-abc;"));
        assert!(cookie_resp.contains("HttpOnly"));
        assert!(cookie_resp.contains("Set-Cookie: idle_hub_client=conta-1:tok-1-abc;"));

        let payload = serde_json::to_string(&TelemetryPayload {
            slot_id: "conta-1".into(),
            seed_mode: true,
            document_cookie: "idle_hub_client=conta-1:tok-1-abc".into(),
            local_storage_account: Some("conta-1".into()),
            local_storage_token: Some("tok-1-abc".into()),
            local_storage_boot_origin: Some("boot-test".into()),
            local_storage_ticks: 4,
            indexed_db_account: Some("conta-1".into()),
            indexed_db_token: Some("tok-1-abc".into()),
            indexed_db_boot_origin: Some("boot-test".into()),
            indexed_db_ticks: 4,
            interval_ticks: 4,
            worker_ticks: 4,
            raf_ticks: 240,
            recent_interval_ms: 1000.0,
            max_interval_ms: 1005.0,
            recent_worker_ms: 1000.0,
            visibility_state: "visible".into(),
            document_hidden: false,
            page_timestamp_ms: 1_700_000_000_000,
        })
        .unwrap();

        let telemetry_req = format!(
            "POST /api/telemetry HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: idle_hub_httponly=conta-1:tok-1-abc; idle_hub_client=conta-1:tok-1-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            payload.len(),
            payload
        );
        let telemetry_resp = send_raw_http(addr, &telemetry_req);
        assert!(telemetry_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(telemetry_resp.contains("conta-1:tok-1-abc"));

        let snap = store.snapshot();
        assert!(snap.isolation.passed);
        assert_eq!(snap.sessions["conta-1"].beacon_count, 1);

        server.stop();
    }
}

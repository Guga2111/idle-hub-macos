use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::Value;

use crate::config::DEFAULT_BIND_ADDR;

const MAX_HEALTHCHECK_RESPONSE_BYTES: usize = 16 * 1024;
const HEALTHCHECK_TIMEOUT: Duration = Duration::from_secs(3);

/// Executa uma sonda HTTP loopback contra `GET /healthz` para uso em `HEALTHCHECK`
/// de container e validações operacionais sem depender de `curl`/`wget` na imagem.
pub fn run_healthcheck(
    bind_addr_override: Option<&str>,
    expected_sha: Option<&str>,
) -> Result<Value, String> {
    let raw_addr = bind_addr_override
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(DEFAULT_BIND_ADDR);
    let target = resolve_healthcheck_target(raw_addr)?;

    let mut stream = TcpStream::connect_timeout(&target, HEALTHCHECK_TIMEOUT)
        .map_err(|err| format!("falha ao conectar em {target}: {err}"))?;
    let _ = stream.set_read_timeout(Some(HEALTHCHECK_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HEALTHCHECK_TIMEOUT));

    let request = format!(
        "GET /healthz HTTP/1.1\r\nHost: {target}\r\nUser-Agent: idle-hub-healthcheck\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|err| format!("falha ao enviar requisição /healthz: {err}"))?;

    let mut buffer = Vec::with_capacity(1024);
    stream
        .take(MAX_HEALTHCHECK_RESPONSE_BYTES as u64)
        .read_to_end(&mut buffer)
        .map_err(|err| format!("falha ao ler resposta de /healthz: {err}"))?;

    let raw_response = String::from_utf8(buffer)
        .map_err(|_| "resposta de /healthz não é UTF-8 válido".to_string())?;
    validate_healthcheck_http_response(&raw_response, expected_sha)
}

pub fn resolve_healthcheck_target(raw_bind_addr: &str) -> Result<SocketAddr, String> {
    let parsed: SocketAddr = raw_bind_addr
        .trim()
        .parse()
        .map_err(|err| format!("IDLE_HUB_BIND_ADDR inválido '{raw_bind_addr}': {err}"))?;
    let target_ip = match parsed.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        other => other,
    };
    Ok(SocketAddr::new(target_ip, parsed.port()))
}

pub fn validate_healthcheck_http_response(
    raw_response: &str,
    expected_sha: Option<&str>,
) -> Result<Value, String> {
    let (headers_part, body_part) = raw_response
        .split_once("\r\n\r\n")
        .ok_or_else(|| "resposta HTTP inválida de /healthz (cabeçalhos incompletos)".to_string())?;

    let status_line = headers_part.lines().next().unwrap_or("");
    let mut parts = status_line.split_whitespace();
    let protocol = parts.next().unwrap_or("");
    let status_code = parts.next().unwrap_or("");
    if (!protocol.eq_ignore_ascii_case("HTTP/1.1") && !protocol.eq_ignore_ascii_case("HTTP/1.0"))
        || status_code != "200"
    {
        return Err(format!(
            "/healthz retornou status não saudável: '{status_line}'"
        ));
    }

    let decoded_body = decode_body_if_chunked(headers_part, body_part)?;
    let payload: Value = serde_json::from_str(decoded_body.trim())
        .map_err(|err| format!("corpo JSON inválido em /healthz: {err}"))?;

    if payload.get("status").and_then(Value::as_str) != Some("ok") {
        return Err(format!(
            "/healthz reportou status diferente de ok: {payload}"
        ));
    }
    if payload.get("database").and_then(Value::as_str) != Some("ok") {
        return Err(format!(
            "/healthz reportou banco de dados diferente de ok: {payload}"
        ));
    }
    if payload.get("service").and_then(Value::as_str) != Some("idle-hub-server") {
        return Err(format!("/healthz reportou serviço inesperado: {payload}"));
    }

    if let Some(expected) = expected_sha.map(str::trim).filter(|v| !v.is_empty()) {
        let actual = payload.get("git_sha").and_then(Value::as_str).unwrap_or("");
        if actual != expected {
            return Err(format!(
                "git_sha divergente em /healthz: esperado '{expected}', recebido '{actual}'"
            ));
        }
    }

    Ok(payload)
}

fn decode_body_if_chunked(headers_part: &str, body_part: &str) -> Result<String, String> {
    let is_chunked = headers_part.lines().skip(1).any(|line| {
        if let Some((name, value)) = line.split_once(':') {
            name.trim().eq_ignore_ascii_case("transfer-encoding")
                && value.to_ascii_lowercase().contains("chunked")
        } else {
            false
        }
    });

    if !is_chunked {
        return Ok(body_part.to_string());
    }

    let mut rest = body_part;
    let mut out = String::new();
    loop {
        let Some((size_line, after_size)) = rest.split_once("\r\n") else {
            return Err("resposta chunked truncada em /healthz".to_string());
        };
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| format!("tamanho de chunk inválido em /healthz: '{size_line}'"))?;
        if size == 0 {
            break;
        }
        if after_size.len() < size + 2 {
            return Err("chunk incompleto na resposta de /healthz".to_string());
        }
        out.push_str(&after_size[..size]);
        rest = &after_size[size + 2..];
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_unspecified_bind_addresses_to_loopback() {
        assert_eq!(
            resolve_healthcheck_target("0.0.0.0:3000").unwrap(),
            SocketAddr::from(([127, 0, 0, 1], 3000))
        );
        assert_eq!(
            resolve_healthcheck_target("[::]:4040").unwrap(),
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 4040)
        );
        assert_eq!(
            resolve_healthcheck_target("127.0.0.1:8085").unwrap(),
            SocketAddr::from(([127, 0, 0, 1], 8085))
        );
    }

    #[test]
    fn validates_healthy_response_and_expected_sha() {
        let ok_resp = concat!(
            "HTTP/1.1 200 OK\r\n",
            "content-type: application/json\r\n",
            "\r\n",
            r#"{"status":"ok","service":"idle-hub-server","database":"ok","version":"0.1.0","git_sha":"2f59986abcdef1234567890abcdef1234567890a"}"#
        );

        let payload = validate_healthcheck_http_response(
            ok_resp,
            Some("2f59986abcdef1234567890abcdef1234567890a"),
        )
        .unwrap();
        assert_eq!(payload["status"], "ok");
        assert_eq!(
            payload["git_sha"],
            "2f59986abcdef1234567890abcdef1234567890a"
        );

        let mismatch = validate_healthcheck_http_response(ok_resp, Some("deadbeef")).unwrap_err();
        assert!(mismatch.contains("git_sha divergente"));
    }

    #[test]
    fn rejects_unhealthy_status_and_supports_chunked_encoding() {
        let degraded = concat!(
            "HTTP/1.1 503 Service Unavailable\r\n",
            "content-type: application/json\r\n",
            "\r\n",
            r#"{"status":"degraded","service":"idle-hub-server","database":"error","version":"0.1.0","git_sha":"unknown"}"#
        );
        assert!(validate_healthcheck_http_response(degraded, None).is_err());

        let body = r#"{"status":"ok","service":"idle-hub-server","database":"ok","version":"0.1.0","git_sha":"abc1234"}"#;
        let chunked = format!(
            "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
            body.len(),
            body
        );
        let payload = validate_healthcheck_http_response(&chunked, Some("abc1234")).unwrap();
        assert_eq!(payload["git_sha"], "abc1234");
    }
}

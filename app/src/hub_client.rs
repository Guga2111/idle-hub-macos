use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::catalog::CatalogFetch;

pub const USER_AGENT: &str = concat!("IdleHub-macOS/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, Serialize)]
pub struct StartDeviceLinkRequest {
    pub code_challenge: String,
    pub code_challenge_method: String,
    pub state: String,
    pub redirect_uri: String,
    pub device_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StartDeviceLinkResponse {
    pub request_id: Uuid,
    pub state: String,
    pub device_name: String,
    pub authorization_url: String,
    pub expires_at: String,
    pub expires_in_seconds: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExchangeDeviceLinkRequest {
    pub request_id: Uuid,
    pub code: String,
    pub state: String,
    pub code_verifier: String,
    pub device_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LinkedDeviceInfo {
    pub id: Uuid,
    pub device_name: String,
    pub platform: String,
    pub status: String,
    pub created_at: String,
    pub last_seen_at: String,
    pub revoked_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LinkedUserInfo {
    pub id: Uuid,
    pub email: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ExchangeDeviceLinkResponse {
    pub device: LinkedDeviceInfo,
    pub user: LinkedUserInfo,
    pub device_token: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceStatusOutcome {
    Active {
        device: LinkedDeviceInfo,
        user: LinkedUserInfo,
    },
    /// Servidor respondeu explicitamente 401 indicando vínculo revogado ou credencial inválida.
    Revoked {
        error_code: String,
        message: String,
        revoked_at: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubApiError {
    /// Rede inacessível, timeout, DNS, TLS, 5xx, 429 ou resposta não-API (indisponibilidade).
    Unavailable(String),
    /// Rejeição explícita 4xx da API (ex.: código expirado, já usado ou PKCE inválido).
    Rejected {
        status: u16,
        error_code: String,
        message: String,
    },
}

impl fmt::Display for HubApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(msg) => write!(f, "Serviço do Idle Hub indisponível: {msg}"),
            Self::Rejected { message, .. } => f.write_str(message),
        }
    }
}

impl std::error::Error for HubApiError {}

pub trait HubApiClient: Send + Sync {
    fn start_device_link(
        &self,
        hub_url: &str,
        req: &StartDeviceLinkRequest,
    ) -> Result<StartDeviceLinkResponse, HubApiError>;

    fn exchange_device_link(
        &self,
        hub_url: &str,
        req: &ExchangeDeviceLinkRequest,
    ) -> Result<ExchangeDeviceLinkResponse, HubApiError>;

    fn check_device_status(
        &self,
        hub_url: &str,
        device_token: &str,
    ) -> Result<DeviceStatusOutcome, HubApiError>;

    fn revoke_self_device(&self, hub_url: &str, device_token: &str) -> Result<(), HubApiError>;

    /// Consulta pública (sem credencial) de `GET /api/v1/catalog`. Com
    /// `if_none_match`, o serviço responde `304` se a cópia local ainda for a publicada.
    fn fetch_catalog(
        &self,
        hub_url: &str,
        if_none_match: Option<&str>,
    ) -> Result<CatalogFetch, HubApiError>;
}

#[derive(Debug, Deserialize)]
struct DeviceMeActiveWire {
    status: String,
    device: LinkedDeviceInfo,
    user: LinkedUserInfo,
}

#[derive(Debug, Deserialize)]
struct ApiErrorWire {
    error: String,
    message: Option<String>,
    revoked: Option<bool>,
    revoked_at: Option<String>,
}

/// Classifica a resposta HTTP de `GET /api/v1/devices/me`, distinguindo estritamente:
/// - `200 OK` (`status == "active"`) -> vínculo ativo
/// - `401 Unauthorized` com JSON explícito da API (`device_revoked` ou `invalid_device_token`) -> revogado
/// - `5xx`, `429`, `408` ou corpo não-JSON (ex.: página 502 de proxy/portal) -> indisponibilidade do servidor
pub fn classify_device_me_response(
    status: u16,
    body: &str,
) -> Result<DeviceStatusOutcome, HubApiError> {
    if status == 200 {
        let parsed: DeviceMeActiveWire = serde_json::from_str(body).map_err(|err| {
            HubApiError::Unavailable(format!("resposta JSON inesperada do servidor: {err}"))
        })?;
        if parsed.status == "active" && parsed.device.revoked_at.is_none() {
            return Ok(DeviceStatusOutcome::Active {
                device: parsed.device,
                user: parsed.user,
            });
        }
        return Err(HubApiError::Unavailable(
            "estado de dispositivo inconsistente na resposta do servidor".to_string(),
        ));
    }

    if status == 401 {
        if let Ok(err_wire) = serde_json::from_str::<ApiErrorWire>(body) {
            let is_explicit_device_revocation = err_wire.error == "device_revoked"
                || err_wire.error == "invalid_device_token"
                || err_wire.revoked == Some(true);
            if is_explicit_device_revocation {
                let fallback_msg = if err_wire.error == "device_revoked" {
                    "O vínculo deste Mac foi revogado na sua conta do Idle Hub."
                } else {
                    "A credencial deste Mac não é mais reconhecida pelo Idle Hub."
                };
                return Ok(DeviceStatusOutcome::Revoked {
                    error_code: err_wire.error,
                    message: err_wire.message.unwrap_or_else(|| fallback_msg.to_string()),
                    revoked_at: err_wire.revoked_at,
                });
            }
        }
        // Um 401 sem JSON da API (ex.: proxy corporativo / gateway) não deve revogar o Mac falsamente.
        return Err(HubApiError::Unavailable(
            "resposta HTTP 401 não reconhecida como revogação da API do Idle Hub".to_string(),
        ));
    }

    if status >= 500 || status == 408 || status == 429 {
        return Err(HubApiError::Unavailable(format!(
            "servidor retornou HTTP {status}"
        )));
    }

    Err(HubApiError::Unavailable(format!(
        "resposta inesperada HTTP {status} ao verificar vínculo"
    )))
}

pub fn parse_api_rejection(status: u16, body: &str) -> HubApiError {
    if status >= 500 || status == 408 {
        return HubApiError::Unavailable(format!("servidor retornou HTTP {status}"));
    }
    if let Ok(val) = serde_json::from_str::<Value>(body) {
        if let Some(error_code) = val.get("error").and_then(Value::as_str) {
            let message = val
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Solicitação rejeitada pelo servidor do Idle Hub.")
                .to_string();
            return HubApiError::Rejected {
                status,
                error_code: error_code.to_string(),
                message,
            };
        }
    }
    if status == 429 {
        return HubApiError::Rejected {
            status,
            error_code: "rate_limited".to_string(),
            message: "Muitas tentativas em pouco tempo. Aguarde alguns segundos.".to_string(),
        };
    }
    HubApiError::Unavailable(format!("resposta inesperada HTTP {status}"))
}

#[cfg(target_os = "macos")]
pub use macos_http::NsUrlSessionHubClient;

#[cfg(target_os = "macos")]
mod macos_http {
    use std::sync::mpsc;
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::{msg_send, ClassType};
    use objc2_foundation::{
        ns_string, NSData, NSError, NSHTTPURLResponse, NSInteger, NSMutableURLRequest, NSString,
        NSURLRequest, NSURLRequestCachePolicy, NSURLResponse, NSURLSession,
        NSURLSessionConfiguration, NSURL,
    };

    use super::*;
    use crate::catalog::classify_catalog_response;

    const REQUEST_TIMEOUT_SECS: f64 = 6.0;
    const RESOURCE_TIMEOUT_SECS: f64 = 10.0;

    #[derive(Debug, Default, Clone)]
    pub struct NsUrlSessionHubClient;

    struct HttpReply {
        status: u16,
        body: String,
        etag: Option<String>,
    }

    impl NsUrlSessionHubClient {
        pub fn new() -> Self {
            Self
        }

        fn send_request(
            &self,
            method: &str,
            url_str: &str,
            bearer_token: Option<&str>,
            json_body: Option<&[u8]>,
            if_none_match: Option<&str>,
        ) -> Result<HttpReply, HubApiError> {
            let ns_url_str = NSString::from_str(url_str);
            let Some(ns_url) = NSURL::URLWithString(&ns_url_str) else {
                return Err(HubApiError::Unavailable(format!(
                    "URL do servidor inválida: {url_str}"
                )));
            };

            let req = NSMutableURLRequest::requestWithURL(&ns_url);
            req.setHTTPMethod(&NSString::from_str(method));
            req.setTimeoutInterval(REQUEST_TIMEOUT_SECS);
            req.setValue_forHTTPHeaderField(
                Some(ns_string!("application/json")),
                ns_string!("Accept"),
            );
            let user_agent = NSString::from_str(USER_AGENT);
            req.setValue_forHTTPHeaderField(Some(&user_agent), ns_string!("User-Agent"));

            if let Some(token) = bearer_token {
                let auth_val = NSString::from_str(&format!("Bearer {token}"));
                req.setValue_forHTTPHeaderField(Some(&auth_val), ns_string!("Authorization"));
            }

            if let Some(tag) = if_none_match {
                // A revalidação é feita por nós com o ETag guardado no SQLite;
                // o cache HTTP do sistema não deve responder no lugar do serviço.
                req.setCachePolicy(NSURLRequestCachePolicy::ReloadIgnoringLocalCacheData);
                req.setValue_forHTTPHeaderField(
                    Some(&NSString::from_str(tag)),
                    ns_string!("If-None-Match"),
                );
            }

            if let Some(body) = json_body {
                req.setValue_forHTTPHeaderField(
                    Some(ns_string!("application/json; charset=utf-8")),
                    ns_string!("Content-Type"),
                );
                let data = NSData::with_bytes(body);
                req.setHTTPBody(Some(&data));
            }

            let session_cfg = NSURLSessionConfiguration::ephemeralSessionConfiguration();
            session_cfg.setTimeoutIntervalForRequest(REQUEST_TIMEOUT_SECS);
            session_cfg.setTimeoutIntervalForResource(RESOURCE_TIMEOUT_SECS);
            let session = NSURLSession::sessionWithConfiguration(&session_cfg);

            let (tx, rx) = mpsc::channel::<Result<HttpReply, HubApiError>>();
            let handler = RcBlock::new(
                move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
                    let result = if !error.is_null() {
                        let err_ref = unsafe { &*error };
                        Err(HubApiError::Unavailable(
                            err_ref.localizedDescription().to_string(),
                        ))
                    } else if response.is_null() {
                        Err(HubApiError::Unavailable(
                            "sem resposta HTTP do servidor".to_string(),
                        ))
                    } else {
                        let resp_ref = unsafe { &*response };
                        let is_http: bool = unsafe {
                            msg_send![resp_ref, isKindOfClass: NSHTTPURLResponse::class()]
                        };
                        if !is_http {
                            Err(HubApiError::Unavailable(
                                "resposta não-HTTP recebida".to_string(),
                            ))
                        } else {
                            let status_code: NSInteger = unsafe { msg_send![resp_ref, statusCode] };
                            let status_u16 = u16::try_from(status_code).unwrap_or(500);
                            let etag: Option<Retained<NSString>> = unsafe {
                                msg_send![resp_ref, valueForHTTPHeaderField: ns_string!("ETag")]
                            };
                            let body_text = if data.is_null() {
                                String::new()
                            } else {
                                let data_ref = unsafe { &*data };
                                let bytes = data_ref.to_vec();
                                String::from_utf8_lossy(&bytes).into_owned()
                            };
                            Ok(HttpReply {
                                status: status_u16,
                                body: body_text,
                                etag: etag.map(|tag| tag.to_string()),
                            })
                        }
                    };
                    let _ = tx.send(result);
                },
            );

            let url_req: Retained<NSURLRequest> = Retained::into_super(req);
            let task = unsafe { session.dataTaskWithRequest_completionHandler(&url_req, &handler) };
            task.resume();
            session.finishTasksAndInvalidate();

            rx.recv_timeout(Duration::from_secs(12)).map_err(|_| {
                HubApiError::Unavailable(
                    "tempo limite esgotado ao comunicar com o servidor do Idle Hub".to_string(),
                )
            })?
        }
    }

    impl HubApiClient for NsUrlSessionHubClient {
        fn start_device_link(
            &self,
            hub_url: &str,
            req: &StartDeviceLinkRequest,
        ) -> Result<StartDeviceLinkResponse, HubApiError> {
            let endpoint = format!(
                "{}/api/v1/device-links/start",
                hub_url.trim_end_matches('/')
            );
            let body = serde_json::to_vec(req).map_err(|err| {
                HubApiError::Unavailable(format!("falha ao serializar requisição: {err}"))
            })?;
            let HttpReply {
                status,
                body: resp_body,
                ..
            } = self.send_request("POST", &endpoint, None, Some(&body), None)?;
            if status == 201 || status == 200 {
                serde_json::from_str(&resp_body).map_err(|err| {
                    HubApiError::Unavailable(format!("resposta inválida ao iniciar vínculo: {err}"))
                })
            } else {
                Err(parse_api_rejection(status, &resp_body))
            }
        }

        fn exchange_device_link(
            &self,
            hub_url: &str,
            req: &ExchangeDeviceLinkRequest,
        ) -> Result<ExchangeDeviceLinkResponse, HubApiError> {
            let endpoint = format!(
                "{}/api/v1/device-links/exchange",
                hub_url.trim_end_matches('/')
            );
            let body = serde_json::to_vec(req).map_err(|err| {
                HubApiError::Unavailable(format!("falha ao serializar troca de código: {err}"))
            })?;
            let HttpReply {
                status,
                body: resp_body,
                ..
            } = self.send_request("POST", &endpoint, None, Some(&body), None)?;
            if status == 200 {
                serde_json::from_str(&resp_body).map_err(|err| {
                    HubApiError::Unavailable(format!(
                        "resposta inválida ao concluir vínculo: {err}"
                    ))
                })
            } else {
                Err(parse_api_rejection(status, &resp_body))
            }
        }

        fn check_device_status(
            &self,
            hub_url: &str,
            device_token: &str,
        ) -> Result<DeviceStatusOutcome, HubApiError> {
            let endpoint = format!("{}/api/v1/devices/me", hub_url.trim_end_matches('/'));
            let HttpReply {
                status,
                body: resp_body,
                ..
            } = self.send_request("GET", &endpoint, Some(device_token), None, None)?;
            classify_device_me_response(status, &resp_body)
        }

        fn revoke_self_device(&self, hub_url: &str, device_token: &str) -> Result<(), HubApiError> {
            let endpoint = format!("{}/api/v1/devices/me/revoke", hub_url.trim_end_matches('/'));
            let HttpReply {
                status,
                body: resp_body,
                ..
            } = self.send_request("POST", &endpoint, Some(device_token), None, None)?;
            if status == 200 || status == 401 {
                Ok(())
            } else {
                Err(parse_api_rejection(status, &resp_body))
            }
        }

        fn fetch_catalog(
            &self,
            hub_url: &str,
            if_none_match: Option<&str>,
        ) -> Result<CatalogFetch, HubApiError> {
            let endpoint = format!("{}/api/v1/catalog", hub_url.trim_end_matches('/'));
            let reply = self.send_request("GET", &endpoint, None, None, if_none_match)?;
            classify_catalog_response(reply.status, &reply.body, reply.etag.as_deref())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_active_revoked_and_unavailable_responses_strictly() {
        let active_body = r#"{
            "status": "active",
            "device": {
                "id": "550e8400-e29b-41d4-a716-446655440000",
                "device_name": "MacBook Pro",
                "platform": "macos",
                "status": "active",
                "created_at": "2026-12-14T00:00:00Z",
                "last_seen_at": "2026-12-14T00:05:00Z",
                "revoked_at": null
            },
            "user": {
                "id": "550e8400-e29b-41d4-a716-446655440001",
                "email": "jogadora@example.com",
                "created_at": "2026-12-14T00:00:00Z"
            }
        }"#;
        let ok = classify_device_me_response(200, active_body).unwrap();
        assert!(matches!(ok, DeviceStatusOutcome::Active { .. }));

        let revoked_body = r#"{
            "error": "device_revoked",
            "revoked": true,
            "revoked_at": "2026-12-14T01:00:00Z",
            "message": "O vínculo deste Mac foi revogado."
        }"#;
        let rev = classify_device_me_response(401, revoked_body).unwrap();
        match rev {
            DeviceStatusOutcome::Revoked {
                error_code,
                revoked_at,
                ..
            } => {
                assert_eq!(error_code, "device_revoked");
                assert_eq!(revoked_at.as_deref(), Some("2026-12-14T01:00:00Z"));
            }
            other => panic!("esperava Revoked, obtido {other:?}"),
        }

        // 503, 500, 429 e 401 HTML de proxy são tratados como indisponibilidade, NUNCA revogação.
        assert!(matches!(
            classify_device_me_response(503, "Service Unavailable"),
            Err(HubApiError::Unavailable(_))
        ));
        assert!(matches!(
            classify_device_me_response(500, "Internal Server Error"),
            Err(HubApiError::Unavailable(_))
        ));
        assert!(matches!(
            classify_device_me_response(429, r#"{"error":"rate_limited"}"#),
            Err(HubApiError::Unavailable(_))
        ));
        assert!(matches!(
            classify_device_me_response(401, "<html>Proxy Auth Required</html>"),
            Err(HubApiError::Unavailable(_))
        ));
    }

    #[test]
    fn user_agent_matches_cargo_package_version() {
        assert_eq!(
            USER_AGENT,
            format!("IdleHub-macOS/{}", env!("CARGO_PKG_VERSION"))
        );
    }
}

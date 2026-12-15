use std::io::{BufRead, BufReader, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use url::Url;
use uuid::Uuid;

use crate::hub_client::{
    DeviceStatusOutcome, ExchangeDeviceLinkRequest, HubApiClient, HubApiError,
    StartDeviceLinkRequest,
};
use crate::keychain::{DeviceCredentialStore, StoredDeviceCredential};
use crate::model::MAX_LABEL_LEN;

pub const DEFAULT_HUB_URL: &str = "http://127.0.0.1:3000";
const BASE64URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkcePair {
    pub code_verifier: String,
    pub code_challenge: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedLinkStart {
    pub hub_url: String,
    pub device_name: String,
    pub state: String,
    pub pkce: PkcePair,
    pub redirect_uri: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingLinkAttempt {
    pub request_id: Uuid,
    pub hub_url: String,
    pub device_name: String,
    pub state: String,
    pub code_verifier: String,
    pub redirect_uri: String,
    pub authorization_url: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartLinkResult {
    pub request_id: Uuid,
    pub authorization_url: String,
    pub redirect_uri: String,
    pub state: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ActivationState {
    Unlinked,
    Linking {
        request_id: Uuid,
        hub_url: String,
        device_name: String,
        authorization_url: String,
        redirect_uri: String,
        expires_at: String,
    },
    LinkedVerified {
        device_id: Uuid,
        device_name: String,
        user_email: String,
        hub_url: String,
        last_verified_at: Option<i64>,
    },
    LinkedOffline {
        device_id: Uuid,
        device_name: String,
        user_email: String,
        hub_url: String,
        last_verified_at: Option<i64>,
        unavailable_reason: String,
    },
    Revoked {
        device_id: Option<Uuid>,
        user_email: Option<String>,
        reason: String,
        revoked_at: Option<String>,
    },
}

impl ActivationState {
    pub fn allows_game_usage(&self) -> bool {
        matches!(
            self,
            Self::LinkedVerified { .. } | Self::LinkedOffline { .. }
        )
    }

    pub fn status_key(&self) -> &'static str {
        match self {
            Self::Unlinked => "unlinked",
            Self::Linking { .. } => "linking",
            Self::LinkedVerified { .. } => "linked_verified",
            Self::LinkedOffline { .. } => "linked_offline",
            Self::Revoked { .. } => "revoked",
        }
    }

    pub fn is_revoked(&self) -> bool {
        matches!(self, Self::Revoked { .. })
    }

    pub fn is_offline(&self) -> bool {
        matches!(self, Self::LinkedOffline { .. })
    }

    pub fn is_linking(&self) -> bool {
        matches!(self, Self::Linking { .. })
    }

    pub fn user_email(&self) -> Option<&str> {
        match self {
            Self::LinkedVerified { user_email, .. } | Self::LinkedOffline { user_email, .. } => {
                Some(user_email.as_str())
            }
            Self::Revoked { user_email, .. } => user_email.as_deref(),
            _ => None,
        }
    }

    pub fn device_name(&self) -> Option<&str> {
        match self {
            Self::Linking { device_name, .. }
            | Self::LinkedVerified { device_name, .. }
            | Self::LinkedOffline { device_name, .. } => Some(device_name.as_str()),
            _ => None,
        }
    }

    pub fn device_id(&self) -> Option<Uuid> {
        match self {
            Self::LinkedVerified { device_id, .. } | Self::LinkedOffline { device_id, .. } => {
                Some(*device_id)
            }
            Self::Revoked { device_id, .. } => *device_id,
            _ => None,
        }
    }

    pub fn hub_url(&self) -> Option<&str> {
        match self {
            Self::Linking { hub_url, .. }
            | Self::LinkedVerified { hub_url, .. }
            | Self::LinkedOffline { hub_url, .. } => Some(hub_url.as_str()),
            _ => None,
        }
    }
}

/// Fotografia pública e segura do estado de ativação (NUNCA expõe `device_token` nem `code_verifier`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActivationSnapshot {
    pub state: String,
    pub allows_game_usage: bool,
    pub is_revoked: bool,
    pub is_offline: bool,
    pub keychain_backend: String,
    pub keychain_service: String,
    pub keychain_account: String,
    pub has_keychain_credential: bool,
    pub hub_url: String,
    pub device_id: Option<String>,
    pub device_name: String,
    pub user_email: Option<String>,
    pub last_verified_at: Option<i64>,
    pub unavailable_reason: Option<String>,
    pub revoked_reason: Option<String>,
    pub revoked_at: Option<String>,
    pub last_error: Option<String>,
    pub pending_request_id: Option<String>,
    pub pending_authorization_url: Option<String>,
    pub pending_redirect_uri: Option<String>,
    pub default_browser_app_path: Option<String>,
    pub last_browser_open_url: Option<String>,
    pub last_browser_opened: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallbackParams {
    pub code: Option<String>,
    pub state: Option<String>,
    pub request_id: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallbackHttpReply {
    pub status_code: u16,
    pub title: String,
    pub heading: String,
    pub message: String,
}

pub struct ActivationManager {
    store: Arc<dyn DeviceCredentialStore>,
    hub_client: Arc<dyn HubApiClient>,
    configured_hub_url: String,
    configured_device_name: String,
    state: ActivationState,
    pre_linking_state: Option<ActivationState>,
    pending_attempt: Option<PendingLinkAttempt>,
    last_error: Option<String>,
    default_browser_app_path: Option<String>,
    last_browser_open_url: Option<String>,
    last_browser_opened: bool,
}

impl ActivationManager {
    pub fn new(
        store: Arc<dyn DeviceCredentialStore>,
        hub_client: Arc<dyn HubApiClient>,
        configured_hub_url: String,
        configured_device_name: String,
    ) -> Self {
        let mut mgr = Self {
            store,
            hub_client,
            configured_hub_url,
            configured_device_name,
            state: ActivationState::Unlinked,
            pre_linking_state: None,
            pending_attempt: None,
            last_error: None,
            default_browser_app_path: None,
            last_browser_open_url: None,
            last_browser_opened: false,
        };
        mgr.load_initial_from_store();
        mgr
    }

    pub fn load_initial_from_store(&mut self) {
        match self.store.load() {
            Ok(Some(cred)) => {
                self.configured_hub_url = cred.hub_url.clone();
                self.configured_device_name = cred.device_name.clone();
                self.state = ActivationState::LinkedVerified {
                    device_id: cred.device_id,
                    device_name: cred.device_name,
                    user_email: cred.user_email,
                    hub_url: cred.hub_url,
                    last_verified_at: cred.last_verified_at,
                };
                self.last_error = None;
            }
            Ok(None) => {
                self.state = ActivationState::Unlinked;
            }
            Err(err) => {
                self.state = ActivationState::Unlinked;
                self.last_error = Some(err.to_string());
            }
        }
    }

    pub fn store(&self) -> Arc<dyn DeviceCredentialStore> {
        Arc::clone(&self.store)
    }

    pub fn hub_client(&self) -> Arc<dyn HubApiClient> {
        Arc::clone(&self.hub_client)
    }

    pub fn state(&self) -> &ActivationState {
        &self.state
    }

    pub fn configured_hub_url(&self) -> &str {
        &self.configured_hub_url
    }

    /// Serviço do hub para consultas públicas (catálogo): o do vínculo atual,
    /// ou o configurado enquanto o Mac não estiver vinculado.
    pub fn service_hub_url(&self) -> &str {
        match &self.state {
            ActivationState::Linking { hub_url, .. }
            | ActivationState::LinkedVerified { hub_url, .. }
            | ActivationState::LinkedOffline { hub_url, .. } => hub_url,
            ActivationState::Unlinked | ActivationState::Revoked { .. } => &self.configured_hub_url,
        }
    }

    pub fn configured_device_name(&self) -> &str {
        &self.configured_device_name
    }

    pub fn allows_game_usage(&self) -> bool {
        self.state.allows_game_usage()
    }

    pub fn pending_attempt(&self) -> Option<&PendingLinkAttempt> {
        self.pending_attempt.as_ref()
    }

    pub fn set_browser_launch_info(
        &mut self,
        default_browser_app_path: Option<String>,
        opened_url: String,
        opened: bool,
    ) {
        self.default_browser_app_path = default_browser_app_path;
        self.last_browser_open_url = Some(opened_url);
        self.last_browser_opened = opened;
    }

    pub fn set_last_error(&mut self, error: Option<String>) {
        self.last_error = error;
    }

    pub fn prepare_link_start(
        &self,
        raw_hub_url: Option<&str>,
        raw_device_name: Option<&str>,
        redirect_uri: &str,
    ) -> Result<PreparedLinkStart, String> {
        let hub_url = match raw_hub_url {
            Some(raw) if !raw.trim().is_empty() => validate_hub_url(raw)?,
            _ => validate_hub_url(&self.configured_hub_url)?,
        };
        let device_name = match raw_device_name {
            Some(raw) if !raw.trim().is_empty() => sanitize_device_name(Some(raw)),
            _ => sanitize_device_name(Some(&self.configured_device_name)),
        };
        Ok(PreparedLinkStart {
            hub_url,
            device_name,
            state: generate_link_state(),
            pkce: generate_pkce_pair(),
            redirect_uri: redirect_uri.to_string(),
        })
    }

    pub fn apply_started_link(
        &mut self,
        prepared: &PreparedLinkStart,
        start_resp: crate::hub_client::StartDeviceLinkResponse,
    ) -> Result<PendingLinkAttempt, String> {
        if !constant_time_eq(&start_resp.state, &prepared.state) {
            let msg = "O servidor retornou um parâmetro state divergente.".to_string();
            self.last_error = Some(msg.clone());
            return Err(msg);
        }
        if !self.state.is_linking() {
            self.pre_linking_state = Some(self.state.clone());
        }
        self.configured_hub_url = prepared.hub_url.clone();
        self.configured_device_name = prepared.device_name.clone();
        self.last_error = None;

        let attempt = PendingLinkAttempt {
            request_id: start_resp.request_id,
            hub_url: prepared.hub_url.clone(),
            device_name: prepared.device_name.clone(),
            state: prepared.state.clone(),
            code_verifier: prepared.pkce.code_verifier.clone(),
            redirect_uri: prepared.redirect_uri.clone(),
            authorization_url: start_resp.authorization_url.clone(),
            expires_at: start_resp.expires_at.clone(),
        };
        self.pending_attempt = Some(attempt.clone());
        self.state = ActivationState::Linking {
            request_id: start_resp.request_id,
            hub_url: prepared.hub_url.clone(),
            device_name: prepared.device_name.clone(),
            authorization_url: start_resp.authorization_url,
            redirect_uri: prepared.redirect_uri.clone(),
            expires_at: start_resp.expires_at,
        };
        Ok(attempt)
    }

    pub fn apply_completed_credential(&mut self, credential: StoredDeviceCredential) {
        self.pending_attempt = None;
        self.pre_linking_state = None;
        self.last_error = None;
        self.configured_hub_url = credential.hub_url.clone();
        self.configured_device_name = credential.device_name.clone();
        self.state = ActivationState::LinkedVerified {
            device_id: credential.device_id,
            device_name: credential.device_name,
            user_email: credential.user_email,
            hub_url: credential.hub_url,
            last_verified_at: credential.last_verified_at,
        };
    }

    pub fn apply_link_attempt_failure(&mut self, message: String) {
        self.pending_attempt = None;
        self.last_error = Some(message);
        if self.state.is_linking() {
            self.state = self
                .pre_linking_state
                .take()
                .unwrap_or(ActivationState::Unlinked);
        }
    }

    pub fn apply_unlinked(&mut self) {
        self.pending_attempt = None;
        self.pre_linking_state = None;
        self.last_error = None;
        self.state = ActivationState::Unlinked;
    }

    /// Prepara uma nova tentativa de vínculo (PKCE + state + solicitação no servidor).
    pub fn begin_link(
        &mut self,
        raw_hub_url: Option<&str>,
        raw_device_name: Option<&str>,
        redirect_uri: &str,
    ) -> Result<StartLinkResult, String> {
        let hub_url = match raw_hub_url {
            Some(raw) if !raw.trim().is_empty() => validate_hub_url(raw)?,
            _ => validate_hub_url(&self.configured_hub_url)?,
        };
        let device_name = match raw_device_name {
            Some(raw) if !raw.trim().is_empty() => sanitize_device_name(Some(raw)),
            _ => sanitize_device_name(Some(&self.configured_device_name)),
        };

        let pkce = generate_pkce_pair();
        let state = generate_link_state();

        let start_resp = self
            .hub_client
            .start_device_link(
                &hub_url,
                &StartDeviceLinkRequest {
                    code_challenge: pkce.code_challenge,
                    code_challenge_method: "S256".to_string(),
                    state: state.clone(),
                    redirect_uri: redirect_uri.to_string(),
                    device_name: device_name.clone(),
                },
            )
            .map_err(|err| {
                let msg = err.to_string();
                self.last_error = Some(msg.clone());
                msg
            })?;

        if !constant_time_eq(&start_resp.state, &state) {
            let msg = "O servidor retornou um parâmetro state divergente.".to_string();
            self.last_error = Some(msg.clone());
            return Err(msg);
        }

        if !self.state.is_linking() {
            self.pre_linking_state = Some(self.state.clone());
        }
        self.configured_hub_url = hub_url.clone();
        self.configured_device_name = device_name.clone();
        self.last_error = None;

        let attempt = PendingLinkAttempt {
            request_id: start_resp.request_id,
            hub_url: hub_url.clone(),
            device_name: device_name.clone(),
            state: state.clone(),
            code_verifier: pkce.code_verifier,
            redirect_uri: redirect_uri.to_string(),
            authorization_url: start_resp.authorization_url.clone(),
            expires_at: start_resp.expires_at.clone(),
        };
        self.pending_attempt = Some(attempt);
        self.state = ActivationState::Linking {
            request_id: start_resp.request_id,
            hub_url,
            device_name,
            authorization_url: start_resp.authorization_url.clone(),
            redirect_uri: redirect_uri.to_string(),
            expires_at: start_resp.expires_at.clone(),
        };

        Ok(StartLinkResult {
            request_id: start_resp.request_id,
            authorization_url: start_resp.authorization_url,
            redirect_uri: redirect_uri.to_string(),
            state,
            expires_at: start_resp.expires_at,
        })
    }

    pub fn cancel_link(&mut self) {
        self.pending_attempt = None;
        if self.state.is_linking() {
            self.state = self
                .pre_linking_state
                .take()
                .unwrap_or(ActivationState::Unlinked);
        }
    }

    /// Processa o retorno recebido no callback loopback do navegador padrão, validando `state`,
    /// `request_id` e trocando o código de uso único via PKCE antes de gravar no Keychain.
    pub fn complete_callback(
        &mut self,
        params: CallbackParams,
    ) -> Result<StoredDeviceCredential, String> {
        let Some(attempt) = self.pending_attempt.clone() else {
            return Err(
                "Nenhuma tentativa de vínculo está em andamento no aplicativo.".to_string(),
            );
        };

        let Some(ref cb_state) = params.state else {
            return Err(
                "Parâmetro de segurança (state) ausente no retorno do navegador.".to_string(),
            );
        };
        if !constant_time_eq(cb_state, &attempt.state) {
            return Err(
                "O parâmetro de segurança (state) não pertence à tentativa iniciada por este aplicativo."
                    .to_string(),
            );
        }

        if let Some(ref cb_req_id) = params.request_id {
            if cb_req_id.trim() != attempt.request_id.to_string() {
                return Err(
                    "O identificador da solicitação não corresponde à tentativa iniciada pelo aplicativo."
                        .to_string(),
                );
            }
        }

        if let Some(ref err_code) = params.error {
            self.pending_attempt = None;
            let msg = if err_code == "access_denied" {
                "Vínculo cancelado no navegador. Você pode iniciar novamente quando desejar."
                    .to_string()
            } else {
                format!("O navegador retornou erro ao vincular: {err_code}")
            };
            self.last_error = Some(msg.clone());
            self.state = self
                .pre_linking_state
                .take()
                .unwrap_or(ActivationState::Unlinked);
            return Err(msg);
        }

        let Some(code) = params.code.filter(|c| !c.trim().is_empty()) else {
            return Err("Código de autorização ausente no retorno do navegador.".to_string());
        };

        let exchange = self
            .hub_client
            .exchange_device_link(
                &attempt.hub_url,
                &ExchangeDeviceLinkRequest {
                    request_id: attempt.request_id,
                    code,
                    state: attempt.state.clone(),
                    code_verifier: attempt.code_verifier.clone(),
                    device_name: None,
                },
            )
            .map_err(|err| {
                self.pending_attempt = None;
                let msg = err.to_string();
                self.last_error = Some(msg.clone());
                self.state = self
                    .pre_linking_state
                    .take()
                    .unwrap_or(ActivationState::Unlinked);
                msg
            })?;

        let now = unix_now();
        let credential = StoredDeviceCredential {
            hub_url: attempt.hub_url.clone(),
            device_id: exchange.device.id,
            device_name: exchange.device.device_name.clone(),
            user_email: exchange.user.email.clone(),
            device_token: exchange.device_token,
            linked_at: now,
            last_verified_at: Some(now),
        };

        self.store.save(&credential).map_err(|err| {
            self.pending_attempt = None;
            let msg = format!("Não foi possível salvar a credencial nas Chaves do macOS: {err}");
            self.last_error = Some(msg.clone());
            self.state = self
                .pre_linking_state
                .take()
                .unwrap_or(ActivationState::Unlinked);
            msg
        })?;

        self.pending_attempt = None;
        self.pre_linking_state = None;
        self.last_error = None;
        self.configured_hub_url = credential.hub_url.clone();
        self.configured_device_name = credential.device_name.clone();
        self.state = ActivationState::LinkedVerified {
            device_id: credential.device_id,
            device_name: credential.device_name.clone(),
            user_email: credential.user_email.clone(),
            hub_url: credential.hub_url.clone(),
            last_verified_at: credential.last_verified_at,
        };

        Ok(credential)
    }

    /// Verifica o status da credencial armazenada no Keychain contra `GET /api/v1/devices/me`.
    ///
    /// - `Active` -> atualiza `last_verified_at` no Keychain e mantém `LinkedVerified`.
    /// - `Revoked` (401 explícito da API) -> remove credencial revogada do Keychain e muda para `Revoked`.
    /// - `Unavailable` (servidor parado, timeout, DNS, 5xx) -> mantém credencial intacta no Keychain
    ///   e muda para `LinkedOffline`, preservando uso completo dos jogos!
    pub fn verify_current_link(&mut self) -> ActivationState {
        let cred = match self.store.load() {
            Ok(Some(cred)) => cred,
            Ok(None) => {
                if !self.state.is_revoked() && !self.state.is_linking() {
                    self.state = ActivationState::Unlinked;
                }
                return self.state.clone();
            }
            Err(err) => {
                self.last_error = Some(err.to_string());
                return self.state.clone();
            }
        };

        let check_result = self
            .hub_client
            .check_device_status(&cred.hub_url, &cred.device_token);
        self.apply_verification_result(cred, check_result)
    }

    pub fn apply_verification_result(
        &mut self,
        mut cred: StoredDeviceCredential,
        result: Result<DeviceStatusOutcome, HubApiError>,
    ) -> ActivationState {
        match result {
            Ok(DeviceStatusOutcome::Active { device, user }) => {
                let now = unix_now();
                cred.device_name = device.device_name.clone();
                cred.user_email = user.email.clone();
                cred.last_verified_at = Some(now);
                let _ = self.store.save(&cred);

                self.last_error = None;
                self.configured_hub_url = cred.hub_url.clone();
                self.configured_device_name = cred.device_name.clone();
                self.state = ActivationState::LinkedVerified {
                    device_id: device.id,
                    device_name: device.device_name,
                    user_email: user.email,
                    hub_url: cred.hub_url,
                    last_verified_at: Some(now),
                };
            }
            Ok(DeviceStatusOutcome::Revoked {
                message,
                revoked_at,
                ..
            }) => {
                // Revogação explícita confirmada pela API: remove credencial revogada do Keychain.
                let _ = self.store.delete();
                self.pending_attempt = None;
                self.pre_linking_state = None;
                self.last_error = Some(message.clone());
                self.state = ActivationState::Revoked {
                    device_id: Some(cred.device_id),
                    user_email: Some(cred.user_email),
                    reason: message,
                    revoked_at,
                };
            }
            Err(HubApiError::Unavailable(reason))
            | Err(HubApiError::Rejected {
                message: reason, ..
            }) => {
                // Indisponibilidade do servidor: NUNCA revoga nem apaga o Keychain.
                self.last_error = None;
                self.state = ActivationState::LinkedOffline {
                    device_id: cred.device_id,
                    device_name: cred.device_name,
                    user_email: cred.user_email,
                    hub_url: cred.hub_url,
                    last_verified_at: cred.last_verified_at,
                    unavailable_reason: reason,
                };
            }
        }
        self.state.clone()
    }

    /// Desvincula este Mac (tenta revogar no servidor se acessível e remove do Keychain localmente).
    pub fn unlink(&mut self) -> Result<(), String> {
        if let Ok(Some(cred)) = self.store.load() {
            let _ = self
                .hub_client
                .revoke_self_device(&cred.hub_url, &cred.device_token);
        }
        self.store
            .delete()
            .map_err(|err| format!("Falha ao remover credencial das Chaves do macOS: {err}"))?;
        self.pending_attempt = None;
        self.pre_linking_state = None;
        self.last_error = None;
        self.state = ActivationState::Unlinked;
        Ok(())
    }

    pub fn snapshot(&self) -> ActivationSnapshot {
        let has_keychain_credential = self.store.load().ok().flatten().is_some();
        let (last_verified_at, unavailable_reason, revoked_reason, revoked_at) = match &self.state {
            ActivationState::LinkedVerified {
                last_verified_at, ..
            } => (*last_verified_at, None, None, None),
            ActivationState::LinkedOffline {
                last_verified_at,
                unavailable_reason,
                ..
            } => (
                *last_verified_at,
                Some(unavailable_reason.clone()),
                None,
                None,
            ),
            ActivationState::Revoked {
                reason, revoked_at, ..
            } => (None, None, Some(reason.clone()), revoked_at.clone()),
            _ => (None, None, None, None),
        };

        let (pending_request_id, pending_authorization_url, pending_redirect_uri) =
            match &self.pending_attempt {
                Some(att) => (
                    Some(att.request_id.to_string()),
                    Some(att.authorization_url.clone()),
                    Some(att.redirect_uri.clone()),
                ),
                None => (None, None, None),
            };

        ActivationSnapshot {
            state: self.state.status_key().to_string(),
            allows_game_usage: self.state.allows_game_usage(),
            is_revoked: self.state.is_revoked(),
            is_offline: self.state.is_offline(),
            keychain_backend: self.store.backend_name().to_string(),
            keychain_service: self.store.service_name().to_string(),
            keychain_account: self.store.account_name().to_string(),
            has_keychain_credential,
            hub_url: self
                .state
                .hub_url()
                .unwrap_or(&self.configured_hub_url)
                .to_string(),
            device_id: self.state.device_id().map(|id| id.to_string()),
            device_name: self
                .state
                .device_name()
                .unwrap_or(&self.configured_device_name)
                .to_string(),
            user_email: self.state.user_email().map(ToOwned::to_owned),
            last_verified_at,
            unavailable_reason,
            revoked_reason,
            revoked_at,
            last_error: self.last_error.clone(),
            pending_request_id,
            pending_authorization_url,
            pending_redirect_uri,
            default_browser_app_path: self.default_browser_app_path.clone(),
            last_browser_open_url: self.last_browser_open_url.clone(),
            last_browser_opened: self.last_browser_opened,
        }
    }
}

/// Executa fora da thread principal a validação do callback loopback (`state` + `request_id`),
/// a troca do código de uso único via PKCE e a gravação da credencial no Keychain.
/// Retorna `(resposta_http_para_o_navegador, resultado_para_ui, encerrar_listener)`.
pub fn execute_callback_exchange(
    attempt: &PendingLinkAttempt,
    params: &CallbackParams,
    hub_client: &dyn HubApiClient,
    store: &dyn DeviceCredentialStore,
) -> (
    CallbackHttpReply,
    Option<Result<StoredDeviceCredential, String>>,
    bool,
) {
    let Some(ref cb_state) = params.state else {
        return (
            CallbackHttpReply {
                status_code: 400,
                title: "Vínculo inválido".to_string(),
                heading: "Parâmetro de segurança ausente".to_string(),
                message: "Esta resposta não contém o parâmetro state esperado pelo Idle Hub."
                    .to_string(),
            },
            None,
            false,
        );
    };

    if !constant_time_eq(cb_state, &attempt.state) {
        return (
            CallbackHttpReply {
                status_code: 400,
                title: "Tentativa incompatível".to_string(),
                heading: "Vínculo rejeitado por segurança".to_string(),
                message: "O parâmetro state recebido não pertence à tentativa iniciada por este aplicativo. Feche esta aba e tente novamente pelo Idle Hub."
                    .to_string(),
            },
            None,
            false,
        );
    }

    if let Some(ref cb_req_id) = params.request_id {
        if cb_req_id.trim() != attempt.request_id.to_string() {
            return (
                CallbackHttpReply {
                    status_code: 400,
                    title: "Solicitação incompatível".to_string(),
                    heading: "Vínculo rejeitado por segurança".to_string(),
                    message: "O identificador da solicitação não corresponde à tentativa iniciada por este aplicativo."
                        .to_string(),
                },
                None,
                false,
            );
        }
    }

    if let Some(ref err_code) = params.error {
        let msg = if err_code == "access_denied" {
            "Vínculo cancelado no navegador. Você pode iniciar uma nova tentativa quando desejar."
                .to_string()
        } else {
            format!("O navegador retornou erro ao vincular: {err_code}")
        };
        return (
            CallbackHttpReply {
                status_code: 200,
                title: "Vínculo cancelado".to_string(),
                heading: "Vínculo cancelado".to_string(),
                message: "Nenhuma credencial foi salva neste Mac. Você já pode fechar esta aba."
                    .to_string(),
            },
            Some(Err(msg)),
            true,
        );
    }

    let Some(code) = params.code.as_deref().filter(|c| !c.trim().is_empty()) else {
        return (
            CallbackHttpReply {
                status_code: 400,
                title: "Código ausente".to_string(),
                heading: "Código de autorização ausente".to_string(),
                message: "O navegador não retornou um código válido. Inicie o vínculo novamente pelo aplicativo."
                    .to_string(),
            },
            Some(Err(
                "Código de autorização ausente no retorno do navegador.".to_string(),
            )),
            true,
        );
    };

    let exchange = match hub_client.exchange_device_link(
        &attempt.hub_url,
        &ExchangeDeviceLinkRequest {
            request_id: attempt.request_id,
            code: code.to_string(),
            state: attempt.state.clone(),
            code_verifier: attempt.code_verifier.clone(),
            device_name: None,
        },
    ) {
        Ok(resp) => resp,
        Err(err) => {
            let msg = err.to_string();
            return (
                CallbackHttpReply {
                    status_code: 400,
                    title: "Falha ao concluir vínculo".to_string(),
                    heading: "Não foi possível concluir o vínculo".to_string(),
                    message: msg.clone(),
                },
                Some(Err(msg)),
                true,
            );
        }
    };

    let now = unix_now();
    let credential = StoredDeviceCredential {
        hub_url: attempt.hub_url.clone(),
        device_id: exchange.device.id,
        device_name: exchange.device.device_name,
        user_email: exchange.user.email,
        device_token: exchange.device_token,
        linked_at: now,
        last_verified_at: Some(now),
    };

    if let Err(err) = store.save(&credential) {
        let msg = format!("Não foi possível salvar a credencial nas Chaves do macOS: {err}");
        return (
            CallbackHttpReply {
                status_code: 500,
                title: "Erro nas Chaves do macOS".to_string(),
                heading: "Falha ao salvar nas Chaves do macOS".to_string(),
                message: msg.clone(),
            },
            Some(Err(msg)),
            true,
        );
    }

    (
        CallbackHttpReply {
            status_code: 200,
            title: "Mac vinculado".to_string(),
            heading: "Mac vinculado ao Idle Hub".to_string(),
            message: format!(
                "Este Mac ({}) foi vinculado à conta {} e a credencial foi guardada localmente nas Chaves do macOS. Você já pode fechar esta aba e voltar ao Idle Hub.",
                credential.device_name, credential.user_email
            ),
        },
        Some(Ok(credential)),
        true,
    )
}

/// Servidor HTTP loopback efêmero (`127.0.0.1:<porta>/callback`) para receber o retorno
/// do navegador padrão após o usuário aprovar ou recusar o vínculo do Mac.
pub struct LoopbackCallbackListener {
    redirect_uri: String,
    port: u16,
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LoopbackCallbackListener {
    pub fn start<F>(on_callback: F) -> Result<Self, String>
    where
        F: Fn(CallbackParams) -> (CallbackHttpReply, bool) + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|err| format!("falha ao abrir porta loopback de retorno: {err}"))?;
        let port = listener
            .local_addr()
            .map_err(|err| format!("falha ao consultar porta loopback: {err}"))?
            .port();
        listener
            .set_nonblocking(true)
            .map_err(|err| format!("falha ao configurar listener loopback: {err}"))?;

        let redirect_uri = format!("http://127.0.0.1:{port}/callback");
        let stop_flag = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop_flag);

        let handle = thread::Builder::new()
            .name("idle-hub-link-callback".into())
            .spawn(move || {
                let deadline = std::time::Instant::now() + Duration::from_secs(60 * 10);
                while !thread_stop.load(Ordering::Relaxed) && std::time::Instant::now() < deadline {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                            if let Some(done) =
                                handle_loopback_connection(&mut stream, &on_callback)
                            {
                                if done {
                                    break;
                                }
                            }
                        }
                        Err(ref err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(25));
                        }
                        Err(_) => {
                            thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            })
            .map_err(|err| format!("falha ao iniciar thread de callback loopback: {err}"))?;

        Ok(Self {
            redirect_uri,
            port,
            stop_flag,
            handle: Some(handle),
        })
    }

    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for LoopbackCallbackListener {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_loopback_connection<F>(stream: &mut TcpStream, on_callback: &F) -> Option<bool>
where
    F: Fn(CallbackParams) -> (CallbackHttpReply, bool),
{
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).ok()? == 0 {
        return Some(false);
    }

    // Drena cabeçalhos HTTP sem ler corpo arbitrário.
    let mut header_line = String::new();
    for _ in 0..64 {
        header_line.clear();
        let n = reader.read_line(&mut header_line).unwrap_or(0);
        if n == 0 || header_line == "\r\n" || header_line == "\n" {
            break;
        }
    }

    match parse_callback_request_line(&request_line) {
        Ok(Some(params)) => {
            let (reply, should_stop) = on_callback(params);
            let _ = write_http_html_response(stream, &reply);
            Some(should_stop)
        }
        Ok(None) => {
            // Ex.: /favicon.ico — responde 404 silencioso e continua aguardando /callback.
            let _ = write_http_html_response(
                stream,
                &CallbackHttpReply {
                    status_code: 404,
                    title: "Não encontrado".to_string(),
                    heading: "Recurso não encontrado".to_string(),
                    message: "Aguarde o redirecionamento automático do Idle Hub.".to_string(),
                },
            );
            Some(false)
        }
        Err(msg) => {
            let _ = write_http_html_response(
                stream,
                &CallbackHttpReply {
                    status_code: 400,
                    title: "Retorno inválido".to_string(),
                    heading: "Solicitação de retorno inválida".to_string(),
                    message: msg,
                },
            );
            Some(false)
        }
    }
}

pub fn parse_callback_request_line(request_line: &str) -> Result<Option<CallbackParams>, String> {
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if method != "GET" {
        return Err("Método HTTP não suportado no callback local.".to_string());
    }
    let full = format!("http://127.0.0.1{target}");
    let parsed = Url::parse(&full).map_err(|_| "URL de callback malformada.".to_string())?;
    if parsed.path() != "/callback" {
        return Ok(None);
    }

    let mut code = None;
    let mut state = None;
    let mut request_id = None;
    let mut error = None;
    for (k, v) in parsed.query_pairs() {
        match k.as_ref() {
            "code" => code = Some(v.into_owned()),
            "state" => state = Some(v.into_owned()),
            "request_id" => request_id = Some(v.into_owned()),
            "error" => error = Some(v.into_owned()),
            _ => {}
        }
    }

    Ok(Some(CallbackParams {
        code,
        state,
        request_id,
        error,
    }))
}

fn write_http_html_response(
    stream: &mut TcpStream,
    reply: &CallbackHttpReply,
) -> std::io::Result<()> {
    let status_text = match reply.status_code {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Error",
    };
    let body = format!(
        r#"<!DOCTYPE html>
<html lang="pt-BR">
<head>
  <meta charset="utf-8">
  <title>{title} — Idle Hub</title>
  <style>
    body {{ font-family: -apple-system, BlinkMacSystemFont, sans-serif; background: #f5f5f7; color: #14171f; display: flex; align-items: center; justify-content: center; min-height: 100vh; margin: 0; padding: 20px; }}
    .card {{ background: #fff; border: 1px solid #d8dce3; border-radius: 12px; padding: 28px; max-width: 460px; box-shadow: 0 8px 24px rgba(15,23,42,0.08); }}
    h1 {{ margin: 0 0 10px; font-size: 20px; }}
    p {{ margin: 0; font-size: 14px; line-height: 1.5; color: #545d6e; }}
  </style>
</head>
<body>
  <main class="card">
    <h1>{heading}</h1>
    <p>{message}</p>
  </main>
</body>
</html>"#,
        title = escape_html(&reply.title),
        heading = escape_html(&reply.heading),
        message = escape_html(&reply.message),
    );
    let response = format!(
        "HTTP/1.1 {} {status_text}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        reply.status_code,
        body.len()
    );
    stream.write_all(response.as_bytes())?;
    stream.flush()
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            other => out.push(other),
        }
    }
    out
}

pub fn validate_hub_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Informe o endereço do servidor do Idle Hub.".to_string());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("O endereço do servidor não pode conter caracteres de controle.".to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|_| {
        "Endereço do servidor inválido. Informe uma URL https:// (ou http://127.0.0.1 para teste local)."
            .to_string()
    })?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Não inclua usuário ou senha na URL do servidor.".to_string());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("A URL base do servidor não deve conter parâmetros ou fragmentos.".to_string());
    }
    let Some(host) = parsed.host_str() else {
        return Err("Endereço do servidor sem host válido.".to_string());
    };
    let is_loopback = host.eq_ignore_ascii_case("localhost")
        || host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(host)
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());

    match parsed.scheme() {
        "https" => {}
        "http" if is_loopback => {}
        "http" => {
            return Err(
                "Por segurança, servidores remotos do Idle Hub devem usar https:// (http:// é aceito apenas em loopback local)."
                    .to_string(),
            );
        }
        other => {
            return Err(format!(
                "Protocolo \"{other}://\" não suportado para o servidor do Idle Hub."
            ));
        }
    }

    Ok(parsed.as_str().trim_end_matches('/').to_string())
}

pub fn sanitize_device_name(raw: Option<&str>) -> String {
    let cleaned = raw
        .map(|s| {
            s.trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_LABEL_LEN)
                .collect::<String>()
        })
        .unwrap_or_default();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Mac".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn default_mac_device_name() -> String {
    #[cfg(target_os = "macos")]
    {
        // Usa gethostname(3) (leitura direta do kernel via sysctl) em vez de
        // NSProcessInfo.hostName (que aciona NSHost/CFNetwork + mDNS e pode
        // bloquear a thread principal por ~35s em bundles .app no macOS 15+).
        extern "C" {
            fn gethostname(name: *mut std::ffi::c_char, namelen: usize) -> std::ffi::c_int;
        }
        let mut buf = [0u8; 256];
        let rc = unsafe { gethostname(buf.as_mut_ptr().cast(), buf.len()) };
        if rc == 0 {
            let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            if let Ok(raw) = std::str::from_utf8(&buf[..len]) {
                let friendly = raw.strip_suffix(".local").unwrap_or(raw).trim();
                return sanitize_device_name(Some(friendly));
            }
        }
        "Mac".to_string()
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Mac".to_string()
    }
}

pub fn generate_pkce_pair() -> PkcePair {
    let random = random_32_bytes();
    let code_verifier = base64url_encode_no_pad(&random);
    let code_challenge = compute_pkce_s256_challenge(&code_verifier);
    PkcePair {
        code_verifier,
        code_challenge,
    }
}

pub fn generate_link_state() -> String {
    let random = random_32_bytes();
    base64url_encode_no_pad(&random)
}

pub fn compute_pkce_s256_challenge(code_verifier: &str) -> String {
    let digest = sha256_bytes(code_verifier.as_bytes());
    base64url_encode_no_pad(&digest)
}

fn random_32_bytes() -> [u8; 32] {
    #[cfg(target_os = "macos")]
    {
        let mut buf = [0u8; 32];
        let ptr = std::ptr::NonNull::new(buf.as_mut_ptr().cast()).expect("buffer não-nulo");
        let rc = unsafe {
            objc2_security::SecRandomCopyBytes(objc2_security::kSecRandomDefault, buf.len(), ptr)
        };
        if rc == 0 {
            return buf;
        }
    }
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let mut out = [0u8; 32];
    out[..16].copy_from_slice(a.as_bytes());
    out[16..].copy_from_slice(b.as_bytes());
    out
}

pub fn base64url_encode_no_pad(input: &[u8]) -> String {
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    let mut idx = 0;
    while idx < input.len() {
        let b0 = input[idx];
        let b1 = if idx + 1 < input.len() {
            input[idx + 1]
        } else {
            0
        };
        let b2 = if idx + 2 < input.len() {
            input[idx + 2]
        } else {
            0
        };

        let triple = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(BASE64URL_ALPHABET[((triple >> 18) & 0x3F) as usize] as char);
        out.push(BASE64URL_ALPHABET[((triple >> 12) & 0x3F) as usize] as char);
        if idx + 1 < input.len() {
            out.push(BASE64URL_ALPHABET[((triple >> 6) & 0x3F) as usize] as char);
        }
        if idx + 2 < input.len() {
            out.push(BASE64URL_ALPHABET[(triple & 0x3F) as usize] as char);
        }
        idx += 3;
    }
    out
}

/// Implementação pura FIPS 180-4 SHA-256 (sem dependências externas) para PKCE S256.
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            let j = i * 4;
            *word = u32::from_be_bytes([chunk[j], chunk[j + 1], chunk[j + 2], chunk[j + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::hub_client::{
        ExchangeDeviceLinkResponse, LinkedDeviceInfo, LinkedUserInfo, StartDeviceLinkResponse,
    };
    use crate::keychain::InMemoryCredentialStore;

    #[derive(Default)]
    struct MockHubClient {
        next_status: Mutex<Option<Result<DeviceStatusOutcome, HubApiError>>>,
        next_exchange_err: Mutex<Option<HubApiError>>,
        last_start_req: Mutex<Option<StartDeviceLinkRequest>>,
        last_exchange_req: Mutex<Option<ExchangeDeviceLinkRequest>>,
        revoke_called: AtomicBool,
    }

    impl MockHubClient {
        fn set_status(&self, outcome: Result<DeviceStatusOutcome, HubApiError>) {
            *self.next_status.lock().unwrap() = Some(outcome);
        }

        fn set_exchange_err(&self, err: HubApiError) {
            *self.next_exchange_err.lock().unwrap() = Some(err);
        }
    }

    impl HubApiClient for MockHubClient {
        fn start_device_link(
            &self,
            hub_url: &str,
            req: &StartDeviceLinkRequest,
        ) -> Result<StartDeviceLinkResponse, HubApiError> {
            *self.last_start_req.lock().unwrap() = Some(req.clone());
            let request_id = Uuid::new_v4();
            Ok(StartDeviceLinkResponse {
                request_id,
                state: req.state.clone(),
                device_name: req.device_name.clone(),
                authorization_url: format!(
                    "{hub_url}/vincular?request_id={request_id}&state={}",
                    req.state
                ),
                expires_at: "2026-12-14T12:00:00Z".to_string(),
                expires_in_seconds: 300,
            })
        }

        fn exchange_device_link(
            &self,
            _hub_url: &str,
            req: &ExchangeDeviceLinkRequest,
        ) -> Result<ExchangeDeviceLinkResponse, HubApiError> {
            *self.last_exchange_req.lock().unwrap() = Some(req.clone());
            if let Some(err) = self.next_exchange_err.lock().unwrap().take() {
                return Err(err);
            }
            Ok(ExchangeDeviceLinkResponse {
                device: LinkedDeviceInfo {
                    id: Uuid::new_v4(),
                    device_name: req
                        .device_name
                        .clone()
                        .unwrap_or_else(|| "MacBook Pro".to_string()),
                    platform: "macos".to_string(),
                    status: "active".to_string(),
                    created_at: "2026-12-14T10:00:00Z".to_string(),
                    last_seen_at: "2026-12-14T10:00:00Z".to_string(),
                    revoked_at: None,
                },
                user: LinkedUserInfo {
                    id: Uuid::new_v4(),
                    email: "jogadora@example.com".to_string(),
                    created_at: "2026-12-14T09:00:00Z".to_string(),
                },
                device_token:
                    "ihd_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                        .to_string(),
            })
        }

        fn check_device_status(
            &self,
            _hub_url: &str,
            _device_token: &str,
        ) -> Result<DeviceStatusOutcome, HubApiError> {
            self.next_status
                .lock()
                .unwrap()
                .take()
                .unwrap_or(Err(HubApiError::Unavailable("servidor desligado".into())))
        }

        fn revoke_self_device(
            &self,
            _hub_url: &str,
            _device_token: &str,
        ) -> Result<(), HubApiError> {
            self.revoke_called.store(true, Ordering::Relaxed);
            Ok(())
        }

        fn fetch_catalog(
            &self,
            _hub_url: &str,
            _if_none_match: Option<&str>,
        ) -> Result<crate::catalog::CatalogFetch, HubApiError> {
            Err(HubApiError::Unavailable(
                "catálogo fora do escopo do teste".into(),
            ))
        }
    }

    #[test]
    fn pkce_s256_matches_rfc7636_appendix_b_vector() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let expected = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(compute_pkce_s256_challenge(verifier), expected);

        let pair = generate_pkce_pair();
        assert_eq!(pair.code_verifier.len(), 43);
        assert_eq!(pair.code_challenge.len(), 43);
        assert_eq!(
            compute_pkce_s256_challenge(&pair.code_verifier),
            pair.code_challenge
        );
    }

    #[test]
    fn validates_hub_url_and_callback_request_lines() {
        assert_eq!(
            validate_hub_url("https://hub.example.com/").unwrap(),
            "https://hub.example.com"
        );
        assert_eq!(
            validate_hub_url("http://127.0.0.1:3000/").unwrap(),
            "http://127.0.0.1:3000"
        );
        assert_eq!(
            validate_hub_url("http://localhost:8080").unwrap(),
            "http://localhost:8080"
        );
        assert!(validate_hub_url("http://hub.example.com").is_err());
        assert!(validate_hub_url("file:///etc/passwd").is_err());
        assert!(validate_hub_url("https://user:pass@hub.example.com").is_err());

        let parsed = parse_callback_request_line(
            "GET /callback?code=abc123&state=st_xyz&request_id=req1 HTTP/1.1\r\n",
        )
        .unwrap()
        .unwrap();
        assert_eq!(parsed.code.as_deref(), Some("abc123"));
        assert_eq!(parsed.state.as_deref(), Some("st_xyz"));
        assert_eq!(parsed.request_id.as_deref(), Some("req1"));
        assert!(parsed.error.is_none());

        assert!(parse_callback_request_line("GET /favicon.ico HTTP/1.1\r\n")
            .unwrap()
            .is_none());
        assert!(parse_callback_request_line("POST /callback HTTP/1.1\r\n").is_err());
    }

    #[test]
    fn activation_state_machine_links_validates_state_and_persists_in_store() {
        let store = Arc::new(InMemoryCredentialStore::default());
        let client = Arc::new(MockHubClient::default());
        let mut mgr = ActivationManager::new(
            store.clone(),
            client.clone(),
            "http://127.0.0.1:3000".into(),
            "MacBook Pro".into(),
        );

        assert!(!mgr.allows_game_usage());
        assert_eq!(mgr.state().status_key(), "unlinked");

        let started = mgr
            .begin_link(None, None, "http://127.0.0.1:51234/callback")
            .unwrap();
        assert_eq!(mgr.state().status_key(), "linking");
        assert!(!mgr.allows_game_usage());

        // Callback com state divergente é rejeitado sem consumir a tentativa pendente.
        let bad_state = mgr
            .complete_callback(CallbackParams {
                code: Some("code_valid".into()),
                state: Some("state_errado".into()),
                request_id: Some(started.request_id.to_string()),
                error: None,
            })
            .unwrap_err();
        assert!(bad_state.contains("state"));
        assert_eq!(mgr.state().status_key(), "linking");

        // Callback válido troca o código via PKCE e grava credencial no store (Keychain).
        let cred = mgr
            .complete_callback(CallbackParams {
                code: Some("code_valid_123456789012345678901234567890".into()),
                state: Some(started.state.clone()),
                request_id: Some(started.request_id.to_string()),
                error: None,
            })
            .unwrap();
        assert_eq!(cred.user_email, "jogadora@example.com");
        assert_eq!(store.load().unwrap(), Some(cred));
        assert!(mgr.allows_game_usage());
        assert_eq!(mgr.state().status_key(), "linked_verified");

        // Verifica que o PKCE challenge enviado no start corresponde ao verifier enviado no exchange.
        let start_req = client.last_start_req.lock().unwrap().clone().unwrap();
        let ex_req = client.last_exchange_req.lock().unwrap().clone().unwrap();
        assert_eq!(
            compute_pkce_s256_challenge(&ex_req.code_verifier),
            start_req.code_challenge
        );

        // Snapshot público nunca expõe segredo nem verifier.
        let snap_json = serde_json::to_string(&mgr.snapshot()).unwrap();
        assert!(!snap_json.contains("ihd_aaaa"));
        assert!(!snap_json.contains(&ex_req.code_verifier));
    }

    #[test]
    fn offline_continuity_preserves_game_access_and_keychain_credential() {
        let initial_cred = StoredDeviceCredential {
            hub_url: "http://127.0.0.1:3000".into(),
            device_id: Uuid::new_v4(),
            device_name: "MacBook Pro".into(),
            user_email: "offline@example.com".into(),
            device_token: "ihd_1111111111111111111111111111111111111111111111111111111111111111"
                .into(),
            linked_at: 1_700_000_000,
            last_verified_at: Some(1_700_000_000),
        };
        let store = Arc::new(InMemoryCredentialStore::with_credential(
            "com.idlehub.test",
            initial_cred.clone(),
        ));
        let client = Arc::new(MockHubClient::default());
        client.set_status(Err(HubApiError::Unavailable(
            "Connection refused (servidor parado)".into(),
        )));

        let mut mgr = ActivationManager::new(
            store.clone(),
            client.clone(),
            "http://127.0.0.1:3000".into(),
            "MacBook Pro".into(),
        );
        // Ao iniciar com credencial salva no Keychain, já libera jogos sem depender de rede.
        assert!(mgr.allows_game_usage());

        // Ao verificar contra servidor indisponível, muda para linked_offline e mantém acesso aos jogos e credencial salva.
        let after = mgr.verify_current_link();
        assert_eq!(after.status_key(), "linked_offline");
        assert!(after.allows_game_usage());
        assert!(!after.is_revoked());
        assert!(after.is_offline());
        assert_eq!(store.load().unwrap(), Some(initial_cred.clone()));

        // Quando o servidor volta a responder Active, retorna para linked_verified.
        client.set_status(Ok(DeviceStatusOutcome::Active {
            device: LinkedDeviceInfo {
                id: initial_cred.device_id,
                device_name: "MacBook Pro".into(),
                platform: "macos".into(),
                status: "active".into(),
                created_at: "2026-12-14T00:00:00Z".into(),
                last_seen_at: "2026-12-14T01:00:00Z".into(),
                revoked_at: None,
            },
            user: LinkedUserInfo {
                id: Uuid::new_v4(),
                email: "offline@example.com".into(),
                created_at: "2026-12-14T00:00:00Z".into(),
            },
        }));
        let recovered = mgr.verify_current_link();
        assert_eq!(recovered.status_key(), "linked_verified");
        assert!(recovered.allows_game_usage());
    }

    #[test]
    fn explicit_revocation_is_distinct_from_unavailability_and_clears_keychain() {
        let initial_cred = StoredDeviceCredential {
            hub_url: "http://127.0.0.1:3000".into(),
            device_id: Uuid::new_v4(),
            device_name: "Mac Revogado".into(),
            user_email: "revogado@example.com".into(),
            device_token: "ihd_2222222222222222222222222222222222222222222222222222222222222222"
                .into(),
            linked_at: 1_700_000_000,
            last_verified_at: Some(1_700_000_000),
        };
        let store = Arc::new(InMemoryCredentialStore::with_credential(
            "com.idlehub.test",
            initial_cred,
        ));
        let client = Arc::new(MockHubClient::default());
        client.set_status(Ok(DeviceStatusOutcome::Revoked {
            error_code: "device_revoked".into(),
            message: "O vínculo deste Mac foi revogado na sua conta do Idle Hub.".into(),
            revoked_at: Some("2026-12-14T02:00:00Z".into()),
        }));

        let mut mgr = ActivationManager::new(
            store.clone(),
            client.clone(),
            "http://127.0.0.1:3000".into(),
            "Mac Revogado".into(),
        );
        let state = mgr.verify_current_link();
        assert_eq!(state.status_key(), "revoked");
        assert!(state.is_revoked());
        assert!(!state.is_offline());
        assert!(!state.allows_game_usage());
        assert!(store.load().unwrap().is_none());

        // Permite re-vincular após revogação e se a troca falhar retorna para o estado Revoked.
        client.set_exchange_err(HubApiError::Rejected {
            status: 401,
            error_code: "device_link_expired".into(),
            message: "Solicitação expirada.".into(),
        });
        let started = mgr
            .begin_link(None, None, "http://127.0.0.1:51235/callback")
            .unwrap();
        let err = mgr
            .complete_callback(CallbackParams {
                code: Some("expired_code_012345678901234567890123456789".into()),
                state: Some(started.state),
                request_id: Some(started.request_id.to_string()),
                error: None,
            })
            .unwrap_err();
        assert!(err.contains("expirada"));
        assert!(mgr.state().is_revoked());
    }

    #[test]
    fn unlink_revokes_remotely_and_clears_keychain() {
        let initial_cred = StoredDeviceCredential {
            hub_url: "http://127.0.0.1:3000".into(),
            device_id: Uuid::new_v4(),
            device_name: "Mac Desvinculado".into(),
            user_email: "unlink@example.com".into(),
            device_token: "ihd_3333333333333333333333333333333333333333333333333333333333333333"
                .into(),
            linked_at: 1_700_000_000,
            last_verified_at: None,
        };
        let store = Arc::new(InMemoryCredentialStore::with_credential(
            "com.idlehub.test",
            initial_cred,
        ));
        let client = Arc::new(MockHubClient::default());
        let mut mgr = ActivationManager::new(
            store.clone(),
            client.clone(),
            "http://127.0.0.1:3000".into(),
            "Mac Desvinculado".into(),
        );
        assert!(mgr.allows_game_usage());

        mgr.unlink().unwrap();
        assert!(client.revoke_called.load(Ordering::Relaxed));
        assert!(store.load().unwrap().is_none());
        assert_eq!(mgr.state().status_key(), "unlinked");
        assert!(!mgr.allows_game_usage());
    }

    #[test]
    fn default_mac_device_name_is_non_empty_and_strips_local_suffix() {
        let name = default_mac_device_name();
        assert!(!name.trim().is_empty());
        assert!(!name.ends_with(".local"));
        assert!(!name.chars().any(|c| c.is_control()));
    }
}

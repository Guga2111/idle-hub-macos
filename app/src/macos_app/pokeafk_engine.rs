//! Carregador Headless do Motor de Cálculo da Central pokeAFK (`WKWebView` oculta,
//! `nonPersistentDataStore`, zero login).
//!
//! Carrega `https://pokeafk.io/` de forma preguiçosa quando há contas `pokeafk.io`
//! cadastradas (ou sob demanda via "Revalidar motor"), inspeciona hooks públicos de
//! cálculo e versão do bundle, executa a auto-verificação de referência (`Blastoise`
//! Nv. 133 vs `Magcargo` = 1.385 abates/h ±5%), persiste metadados em
//! `pokeafk_engine_cache` e publica o estado de saúde no topo da Central pokeAFK e em
//! Ajustes (`⌘,`).

use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2_foundation::{
    MainThreadMarker, NSError, NSObject, NSObjectProtocol, NSRect, NSString, NSURLRequest, NSURL,
};
use objc2_web_kit::{
    WKNavigation, WKNavigationDelegate, WKScriptMessage, WKScriptMessageHandler,
    WKUserContentController, WKUserScript, WKUserScriptInjectionTime, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore,
};
use serde_json::{json, Value};

use super::{evaluate_in_page_world, script_message_body_to_string, unix_now, AppDelegate};
use crate::game_modules::pokeafk::engine::{verify_reference_case, EngineHealthStatus};
use crate::game_modules::pokeafk::species_catalog::{apply_live_bundle_patch, LiveBundlePatch};
use crate::game_modules::pokeafk::POKEAFK_ENGINE_HANDLER_NAME;

const POKEAFK_ENGINE_URL: &str = "https://pokeafk.io/";
const ENGINE_CACHE_KEY: &str = "engine_probe_status";
const ENGINE_LIVE_PATCH_CACHE_KEY: &str = "engine_live_patch";
const ENGINE_INJECT_JS: &str = include_str!("../../assets/pokeafk/engine_inject.js");

pub(super) struct PokeAfkEngineControls {
    pub(super) webview: Retained<WKWebView>,
    pub(super) user_content_controller: Retained<WKUserContentController>,
    pub(super) _message_handler: Retained<PokeAfkEngineMessageHandler>,
    pub(super) _navigation_delegate: Retained<PokeAfkEngineNavDelegate>,
}

pub(super) struct PokeAfkEngineHandlerIvars {
    owner: Weak<AppDelegate>,
}

define_class!(
    /// Handler `WKScriptMessageHandler` (`idleHubPokeAfkEngine`) do motor headless.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = PokeAfkEngineHandlerIvars]
    pub(super) struct PokeAfkEngineMessageHandler;

    unsafe impl NSObjectProtocol for PokeAfkEngineMessageHandler {}

    unsafe impl WKScriptMessageHandler for PokeAfkEngineMessageHandler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn user_content_controller_did_receive_script_message(
            &self,
            _user_content_controller: &WKUserContentController,
            message: &WKScriptMessage,
        ) {
            let body = unsafe { message.body() };
            let raw = script_message_body_to_string(&body);
            if let Some(owner) = self.ivars().owner.load() {
                owner.handle_pokeafk_engine_probe_message(&raw);
            }
        }
    }
);

impl PokeAfkEngineMessageHandler {
    fn new(mtm: MainThreadMarker, owner: &AppDelegate) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PokeAfkEngineHandlerIvars {
            owner: Weak::new(owner),
        });
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) struct PokeAfkEngineNavIvars {
    owner: Weak<AppDelegate>,
}

define_class!(
    /// Delegate de navegação da `WKWebView` oculta do motor de cálculo pokeAFK.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = PokeAfkEngineNavIvars]
    pub(super) struct PokeAfkEngineNavDelegate;

    unsafe impl NSObjectProtocol for PokeAfkEngineNavDelegate {}

    unsafe impl WKNavigationDelegate for PokeAfkEngineNavDelegate {
        #[unsafe(method(webView:didFinishNavigation:))]
        fn web_view_did_finish_navigation(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
        ) {
            evaluate_in_page_world(
                web_view,
                "window.__idleHubRunPokeAfkEngineProbe && window.__idleHubRunPokeAfkEngineProbe();",
            );
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn web_view_did_fail_navigation(
            &self,
            _web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            if let Some(owner) = self.ivars().owner.load() {
                owner.handle_pokeafk_engine_load_error(&error.localizedDescription().to_string());
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn web_view_did_fail_provisional_navigation(
            &self,
            _web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            if let Some(owner) = self.ivars().owner.load() {
                owner.handle_pokeafk_engine_load_error(&error.localizedDescription().to_string());
            }
        }
    }
);

impl PokeAfkEngineNavDelegate {
    fn new(mtm: MainThreadMarker, owner: &AppDelegate) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PokeAfkEngineNavIvars {
            owner: Weak::new(owner),
        });
        unsafe { msg_send![super(this), init] }
    }
}

impl AppDelegate {
    /// Carrega de forma preguiçosa a `WKWebView` oculta (`nonPersistentDataStore`, sem login)
    /// para validar o motor contra o cliente público `https://pokeafk.io/`.
    pub(super) fn ensure_pokeafk_engine_loaded(&self, force_reload: bool) {
        if self.ivars().is_terminating.get() || !self.has_pokeafk_accounts() {
            return;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };

        let already_created = self.ivars().pokeafk_engine.borrow().is_some();
        if already_created && !force_reload {
            return;
        }

        // Restaura último patch vivo salvo em SQLite antes mesmo da resposta da rede.
        let cached_patch = {
            let guard = self.ivars().context.borrow();
            guard.as_ref().and_then(|ctx| {
                ctx.hub
                    .storage()
                    .load_pokeafk_engine_cache(ENGINE_LIVE_PATCH_CACHE_KEY)
                    .ok()
                    .flatten()
                    .and_then(|entry| {
                        serde_json::from_str::<LiveBundlePatch>(&entry.payload_json).ok()
                    })
            })
        };
        if let Some(patch) = cached_patch.filter(LiveBundlePatch::is_complete) {
            let _ = apply_live_bundle_patch(patch);
        }

        self.set_pokeafk_engine_status(
            EngineHealthStatus::Loading.as_str(),
            EngineHealthStatus::Loading.display_label(),
            "Extraindo módulos públicos ao vivo de https://pokeafk.io/ (sem login) e validando fórmulas oficiais.",
        );

        if already_created && force_reload {
            if let Some(ctrl) = self.ivars().pokeafk_engine.borrow().as_ref() {
                if let Some(url) = NSURL::URLWithString(&NSString::from_str(POKEAFK_ENGINE_URL)) {
                    let req = NSURLRequest::requestWithURL(&url);
                    unsafe {
                        let _ = ctrl.webview.loadRequest(&req);
                    }
                }
            }
            return;
        }

        let ucc = unsafe { WKUserContentController::new(mtm) };
        let msg_handler = PokeAfkEngineMessageHandler::new(mtm, self);
        let nav_delegate = PokeAfkEngineNavDelegate::new(mtm, self);

        let script = unsafe {
            WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(mtm),
                &NSString::from_str(ENGINE_INJECT_JS),
                WKUserScriptInjectionTime::AtDocumentEnd,
                true,
            )
        };
        unsafe {
            ucc.addUserScript(&script);
            ucc.addScriptMessageHandler_name(
                ProtocolObject::from_ref(&*msg_handler),
                &NSString::from_str(POKEAFK_ENGINE_HANDLER_NAME),
            );
        }

        let cfg = unsafe { WKWebViewConfiguration::new(mtm) };
        let non_persistent = unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) };
        unsafe {
            cfg.setUserContentController(&ucc);
            cfg.setWebsiteDataStore(&non_persistent);
        }

        let webview = unsafe {
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), NSRect::ZERO, &cfg)
        };
        unsafe {
            webview.setNavigationDelegate(Some(ProtocolObject::from_ref(&*nav_delegate)));
        }

        if let Some(url) = NSURL::URLWithString(&NSString::from_str(POKEAFK_ENGINE_URL)) {
            let req = NSURLRequest::requestWithURL(&url);
            unsafe {
                let _ = webview.loadRequest(&req);
            }
        }

        *self.ivars().pokeafk_engine.borrow_mut() = Some(PokeAfkEngineControls {
            webview,
            user_content_controller: ucc,
            _message_handler: msg_handler,
            _navigation_delegate: nav_delegate,
        });
    }

    pub(super) fn teardown_pokeafk_engine(&self) {
        if let Some(ctrl) = self.ivars().pokeafk_engine.borrow_mut().take() {
            unsafe {
                ctrl.webview.setNavigationDelegate(None);
                ctrl.user_content_controller
                    .removeScriptMessageHandlerForName(&NSString::from_str(
                        POKEAFK_ENGINE_HANDLER_NAME,
                    ));
                ctrl.user_content_controller.removeAllUserScripts();
                ctrl.webview.stopLoading();
            }
        }
    }

    pub(super) fn handle_pokeafk_engine_probe_message(&self, raw: &str) {
        if self.ivars().is_terminating.get() {
            return;
        }
        let Ok(val) = serde_json::from_str::<Value>(raw) else {
            return;
        };
        let game_version = val
            .get("game_version")
            .and_then(Value::as_str)
            .map(String::from);
        let reported_kph = val
            .get("reported_kills_per_hour")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0);

        let mut live_summary_note = String::new();
        if let Some(patch_val) = val.get("live_patch") {
            // Extração incompleta (um dos módulos falhou) não substitui o último bundle bom.
            let complete_patch = serde_json::from_value::<LiveBundlePatch>(patch_val.clone())
                .ok()
                .filter(LiveBundlePatch::is_complete);
            if let Some(patch) = complete_patch {
                if let Ok(serialized_patch) = serde_json::to_string(&patch) {
                    if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                        let _ = ctx.hub.storage_mut().save_pokeafk_engine_cache(
                            ENGINE_LIVE_PATCH_CACHE_KEY,
                            &serialized_patch,
                            game_version.as_deref(),
                        );
                    }
                }
                let summary = apply_live_bundle_patch(patch);
                let moves_count = val
                    .get("live_moves_count")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if summary.species_updated > 0
                    || summary.hunts_updated > 0
                    || summary.combat_updated
                {
                    live_summary_note = format!(
                        " · Bundle vivo: {} espécies, {} golpes, {} caçadas",
                        summary.species_updated, moves_count, summary.hunts_updated
                    );
                }
            }
        }

        let check = verify_reference_case(reported_kph);
        let version_note = game_version
            .as_deref()
            .map(|v| format!(" · Cliente: {v}"))
            .unwrap_or_default();
        let ala_note = val
            .get("live_alakazam_150_machamp")
            .and_then(|a| a.get("killsHour").and_then(Value::as_f64))
            .map(|kph| format!(" · Alakazam 150/Machamp (ZOt): {:.0}/h", kph))
            .unwrap_or_default();
        let detail = format!(
            "{}{live_summary_note}{version_note}{ala_note}",
            check.detail
        );

        let status_label =
            if !live_summary_note.is_empty() && check.status == EngineHealthStatus::Ok {
                "Motor: OK (bundle vivo)"
            } else {
                check.status.display_label()
            };

        let cache_payload = json!({
            "status": check.status.as_str(),
            "game_version": game_version,
            "local_kills_per_hour": check.local_kills_per_hour,
            "reported_kills_per_hour": check.reported_kills_per_hour,
            "deviation_pct": check.deviation_pct,
            "live_species_count": val.get("live_species_count").and_then(Value::as_u64),
            "live_moves_count": val.get("live_moves_count").and_then(Value::as_u64),
            "checked_at": unix_now(),
        });
        if let Ok(serialized) = serde_json::to_string(&cache_payload) {
            if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                let _ = ctx.hub.storage_mut().save_pokeafk_engine_cache(
                    ENGINE_CACHE_KEY,
                    &serialized,
                    game_version.as_deref(),
                );
            }
        }

        self.set_pokeafk_engine_status(check.status.as_str(), status_label, &detail);
        self.push_pokeafk_ui_state();
    }

    pub(super) fn handle_pokeafk_engine_load_error(&self, err_msg: &str) {
        if self.ivars().is_terminating.get() {
            return;
        }
        let local_check = verify_reference_case(None);
        let cached_version = {
            let guard = self.ivars().context.borrow();
            guard
                .as_ref()
                .and_then(|ctx| {
                    ctx.hub
                        .storage()
                        .load_pokeafk_engine_cache(ENGINE_CACHE_KEY)
                        .ok()
                        .flatten()
                })
                .and_then(|entry| entry.game_version)
        };
        let cache_note = cached_version
            .as_deref()
            .map(|v| format!(" (último cache: {v})"))
            .unwrap_or_default();
        let detail = format!(
            "Sem conexão com pokeafk.io ({err_msg}). Operando com motor local determinístico{cache_note}: {}",
            local_check.detail
        );
        self.set_pokeafk_engine_status(
            EngineHealthStatus::OfflineFallback.as_str(),
            EngineHealthStatus::OfflineFallback.display_label(),
            &detail,
        );
    }
}

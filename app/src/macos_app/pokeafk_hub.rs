//! UI Híbrida e Ponte de Runtime da Central pokeAFK (`pokeafk.io`).
//!
//! Mantém uma única `WKWebView` offline embarcada (`hub.html` + `hub.css` + `hub.js`, zero CDN)
//! que alterna suavemente entre **Tela Principal** (`MainOverlay::PokeAfk`) e **Painel Lateral
//! Redimensionável** (`SidePanelMode::PokeAfk`, compartilhando `panel_divider.rs`) sem perder
//! estado da Central e sem recarregar nenhuma `WKWebView` de jogo.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication,
    NSAutoresizingMaskOptions, NSModalResponseOK, NSOpenPanel, NSView,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};
use objc2_web_kit::{
    WKScriptMessage, WKScriptMessageHandler, WKUserContentController, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore,
};
use serde_json::{json, Value};
use uuid::Uuid;

use super::settings_panel::GameModuleSettingsEntry;
use super::{
    evaluate_in_page_world, script_message_body_to_string, theme, unix_now, AppDelegate,
    MainOverlay, SidePanelMode,
};
use crate::game_modules::pokeafk::analyzer::{
    compute_farm_metrics, parse_analyzer_text, LiveHuntTracker,
};
use crate::game_modules::pokeafk::bridge::{
    build_inspect_now_js, build_set_diagnostic_js, merge_bag_state, merge_trainer_state,
    parse_incoming_payload,
};
use crate::game_modules::pokeafk::engine::{
    available_passes, available_regions, compare_all_trainer_pokemon, compare_two_pokemon,
    compute_calc_rankings, estimate_model_xp_for_hunt, generate_tier_list_v2,
    perfect_moveset_for_species_name, scale_region_level, simulate_hunts,
    simulate_route_comparison, verify_reference_case, BadgesByRegion, HuntFilters, HuntSimRequest,
    IvSet, PokemonSimSpec, RiskLevel, TierListMode, TierListPreset, TierListRequest,
};
use crate::game_modules::pokeafk::models::{
    export_encounters_csv, EncounterFilter, EncounterKind, FarmSession, FarmSessionSource,
    NewDiagnosticSample, NewEncounterRecord, NewRadarHit, NewXpSnapshot, PokeAfkDockMode,
    RadarRule,
};
use crate::game_modules::pokeafk::monitor::parse_monitor_reading;
use crate::game_modules::pokeafk::radar::{evaluate_listings, format_listing_price};
use crate::game_modules::pokeafk::species_catalog::{
    all_known_move_names, all_species, lookup_move_spec, MoveCategory, MoveSpec,
};
use crate::game_modules::pokeafk::types_chart::{
    all_natures, all_types, attack_matchups, defense_matchups, full_type_matrix, parse_type,
    PokemonType,
};
use crate::game_modules::pokeafk::POKEAFK_UI_HANDLER_NAME;
use crate::game_modules::{
    has_module_accounts, module_accounts, module_for_group_key, GameModuleId,
};
use crate::notifications::{
    AlertSoundKind, NotificationKind, NotificationRequest, NotificationSink,
};

const HUB_HTML_TEMPLATE: &str = include_str!("../../assets/pokeafk/hub.html");
pub(super) const HUB_CSS: &str = include_str!("../../assets/pokeafk/hub.css");
const HUB_JS: &str = include_str!("../../assets/pokeafk/hub.js");
const ANALYTICS_JS: &str = include_str!("../../assets/pokeafk/analytics.js");
const LIVES_JS: &str = include_str!("../../assets/pokeafk/lives.js");

fn composed_hub_html() -> String {
    HUB_HTML_TEMPLATE
        .replace("/*__POKEAFK_HUB_CSS__*/", HUB_CSS)
        .replace("/*__POKEAFK_HUB_JS__*/", HUB_JS)
        .replace("/*__POKEAFK_ANALYTICS_JS__*/", ANALYTICS_JS)
        .replace("/*__POKEAFK_LIVES_JS__*/", LIVES_JS)
}

pub(super) struct PokeAfkRuntimeState {
    pub(super) diagnostic_enabled: bool,
    pub(super) dock_mode: PokeAfkDockMode,
    pub(super) last_xp_snapshot_at: HashMap<Uuid, (i64, u64)>,
    pub(super) recent_radar_fingerprints: HashSet<(Uuid, String)>,
    pub(super) recent_encounter_dedup: HashMap<String, i64>,
    pub(super) recent_resource_alert_dedup: HashMap<String, i64>,
    pub(super) last_alert_summary: Option<String>,
    pub(super) live_hunt_tracker: LiveHuntTracker,
    pub(super) engine_status: Value,
}

impl PokeAfkRuntimeState {
    pub(super) fn new(
        diagnostic_enabled: bool,
        dock_mode: PokeAfkDockMode,
        recent_radar_fingerprints: HashSet<(Uuid, String)>,
    ) -> Self {
        let local_check = verify_reference_case(None);
        Self {
            diagnostic_enabled,
            dock_mode,
            last_xp_snapshot_at: HashMap::new(),
            recent_radar_fingerprints,
            recent_encounter_dedup: HashMap::new(),
            recent_resource_alert_dedup: HashMap::new(),
            last_alert_summary: None,
            live_hunt_tracker: LiveHuntTracker::new(),
            engine_status: json!({
                "status": local_check.status.as_str(),
                "label": local_check.status.display_label(),
                "detail": local_check.detail,
            }),
        }
    }
}

pub(super) struct PokeAfkHubControls {
    pub(super) main_overlay: Retained<NSView>,
    pub(super) side_container: Retained<NSView>,
    pub(super) webview: Retained<WKWebView>,
    pub(super) user_content_controller: Retained<WKUserContentController>,
    pub(super) _ui_handler: Retained<PokeAfkUiMessageHandler>,
    pub(super) web_ready: Cell<bool>,
}

pub(super) struct PokeAfkUiMessageHandlerIvars {
    owner: Weak<AppDelegate>,
}

define_class!(
    /// Handler `WKScriptMessageHandler` (`idleHubPokeAfkUi`) da UI embarcada da Central pokeAFK.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = PokeAfkUiMessageHandlerIvars]
    pub(super) struct PokeAfkUiMessageHandler;

    unsafe impl NSObjectProtocol for PokeAfkUiMessageHandler {}

    unsafe impl WKScriptMessageHandler for PokeAfkUiMessageHandler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn user_content_controller_did_receive_script_message(
            &self,
            _user_content_controller: &WKUserContentController,
            message: &WKScriptMessage,
        ) {
            let body = unsafe { message.body() };
            let raw = script_message_body_to_string(&body);
            if let Some(owner) = self.ivars().owner.load() {
                owner.handle_pokeafk_ui_raw_message(&raw);
            }
        }
    }
);

impl PokeAfkUiMessageHandler {
    pub(super) fn new(mtm: MainThreadMarker, owner: &AppDelegate) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PokeAfkUiMessageHandlerIvars {
            owner: Weak::new(owner),
        });
        unsafe { msg_send![super(this), init] }
    }
}

impl AppDelegate {
    pub(super) fn build_pokeafk_hub(
        &self,
        mtm: MainThreadMarker,
        main_bounds: NSRect,
        side_height: f64,
    ) -> PokeAfkHubControls {
        let main_overlay = NSView::initWithFrame(NSView::alloc(mtm), main_bounds);
        main_overlay.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        main_overlay.setHidden(true);

        let side_container = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::ZERO, NSSize::new(420.0, side_height.max(300.0))),
        );
        side_container.setHidden(true);

        let ucc = unsafe { WKUserContentController::new(mtm) };
        let ui_handler = PokeAfkUiMessageHandler::new(mtm, self);
        unsafe {
            ucc.addScriptMessageHandler_name(
                ProtocolObject::from_ref(&*ui_handler),
                &NSString::from_str(POKEAFK_UI_HANDLER_NAME),
            );
        }

        let cfg = unsafe { WKWebViewConfiguration::new(mtm) };
        let non_persistent = unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) };
        unsafe {
            cfg.setUserContentController(&ucc);
            cfg.setWebsiteDataStore(&non_persistent);
        }

        let webview = unsafe {
            WKWebView::initWithFrame_configuration(
                WKWebView::alloc(mtm),
                main_overlay.bounds(),
                &cfg,
            )
        };
        webview.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        main_overlay.addSubview(&webview);

        let html = composed_hub_html();
        let ns_html = NSString::from_str(&html);
        unsafe {
            let _ = webview.loadHTMLString_baseURL(&ns_html, None);
        }

        PokeAfkHubControls {
            main_overlay,
            side_container,
            webview,
            user_content_controller: ucc,
            _ui_handler: ui_handler,
            web_ready: Cell::new(false),
        }
    }

    pub(super) fn teardown_pokeafk_hub(&self) {
        if let Some(ctrl) = self.ivars().pokeafk_hub.get() {
            unsafe {
                ctrl.user_content_controller
                    .removeScriptMessageHandlerForName(&NSString::from_str(
                        POKEAFK_UI_HANDLER_NAME,
                    ));
                ctrl.user_content_controller.removeAllUserScripts();
                ctrl.webview.stopLoading();
            }
            ctrl.webview.removeFromSuperview();
        }
    }

    /// Indica se existe ao menos uma conta `pokeafk.io` cadastrada no hub.
    pub(super) fn has_pokeafk_accounts(&self) -> bool {
        let guard = self.ivars().context.borrow();
        let Some(ctx) = guard.as_ref() else {
            return false;
        };
        ctx.hub
            .sidebar_groups()
            .map(|groups| has_module_accounts(&groups, GameModuleId::PokeAfk))
            .unwrap_or(false)
    }

    pub(super) fn is_pokeafk_hub_open(&self) -> bool {
        self.ivars().overlay.get() == MainOverlay::PokeAfk
            || self.ivars().side_panel_mode.get() == SidePanelMode::PokeAfk
    }

    /// Alterna abertura/fechamento da Central pokeAFK respeitando o modo de encaixe persistido.
    pub(super) fn toggle_pokeafk_hub(&self) {
        if !self.activation_allows_games() || !self.has_pokeafk_accounts() {
            return;
        }
        if self.is_pokeafk_hub_open() {
            self.close_pokeafk_hub();
            return;
        }
        let dock_mode = self.ivars().pokeafk_state.borrow().dock_mode;
        self.open_pokeafk_hub_in_mode(dock_mode);
    }

    pub(super) fn open_pokeafk_hub_in_mode(&self, mode: PokeAfkDockMode) {
        if !self.activation_allows_games() || !self.has_pokeafk_accounts() {
            return;
        }
        match mode {
            PokeAfkDockMode::Main => {
                if self.ivars().side_panel_mode.get() == SidePanelMode::PokeAfk {
                    self.ivars().side_panel_mode.set(SidePanelMode::Closed);
                }
                self.ivars().overlay.set(MainOverlay::PokeAfk);
            }
            PokeAfkDockMode::Panel => {
                if self.ivars().overlay.get() == MainOverlay::PokeAfk {
                    self.leave_info_panel();
                }
                if self.ivars().side_panel_mode.get() == SidePanelMode::Live {
                    self.close_live_panel();
                }
                self.ivars().side_panel_mode.set(SidePanelMode::PokeAfk);
            }
        }
        self.sync_pokeafk_webview_host();
        self.sync_pokeafk_theme();
        self.ensure_pokeafk_engine_loaded(false);
        self.push_pokeafk_ui_state();
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.relayout_views();
        self.update_window_title();
    }

    pub(super) fn close_pokeafk_hub(&self) {
        if self.ivars().overlay.get() == MainOverlay::PokeAfk {
            self.leave_info_panel();
        }
        if self.ivars().side_panel_mode.get() == SidePanelMode::PokeAfk {
            self.ivars().side_panel_mode.set(SidePanelMode::Closed);
        }
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.relayout_views();
        self.update_window_title();
        self.focus_active_surface();
    }

    pub(super) fn toggle_pokeafk_dock_mode(&self) {
        let next = self.ivars().pokeafk_state.borrow().dock_mode.toggle();
        self.ivars().pokeafk_state.borrow_mut().dock_mode = next;
        if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
            let _ = ctx.hub.storage_mut().set_pokeafk_dock_mode(next);
        }
        self.open_pokeafk_hub_in_mode(next);
    }

    /// Garante que a Central pokeAFK se fecha se a última conta `pokeafk.io` for removida.
    pub(super) fn reconcile_pokeafk_visibility(&self) {
        if !self.has_pokeafk_accounts() {
            if self.is_pokeafk_hub_open() {
                self.close_pokeafk_hub();
            }
            self.close_hunt_monitor();
            self.teardown_pokeafk_engine();
        } else {
            self.push_hunt_monitor();
            self.ensure_pokeafk_engine_loaded(false);
            if self.is_pokeafk_hub_open() {
                self.push_pokeafk_ui_state();
            }
        }
    }

    /// Move a única `WKWebView` embarcada da Central pokeAFK entre `main_overlay` e `side_container`
    /// preservando o DOM e sem recarregar nem a Central nem qualquer aba de jogo.
    pub(super) fn sync_pokeafk_webview_host(&self) {
        let Some(ctrl) = self.ivars().pokeafk_hub.get() else {
            return;
        };
        let target: &NSView = if self.ivars().side_panel_mode.get() == SidePanelMode::PokeAfk {
            &ctrl.side_container
        } else {
            &ctrl.main_overlay
        };
        let already_in_target = unsafe { ctrl.webview.superview() }
            .is_some_and(|sv| std::ptr::eq(&*sv as *const NSView, target as *const NSView));
        if !already_in_target {
            ctrl.webview.removeFromSuperview();
            ctrl.webview.setFrame(target.bounds());
            target.addSubview(&ctrl.webview);
        } else {
            ctrl.webview.setFrame(target.bounds());
        }
    }

    /// Tema atual para as páginas embarcadas da Central e do Monitor.
    pub(super) fn web_theme_json(&self) -> Value {
        json!({
            "dark": self.is_dark_appearance(),
            "highContrast": theme::increased_contrast(),
            "designTheme": self.current_app_settings().design_theme.as_str(),
        })
    }

    pub(super) fn sync_pokeafk_theme(&self) {
        self.sync_hunt_monitor_theme();
        let Some(ctrl) = self.ivars().pokeafk_hub.get() else {
            return;
        };
        if !ctrl.web_ready.get() {
            return;
        }
        let js = format!(
            "window.pokeAfkHub && window.pokeAfkHub.setTheme({});",
            self.web_theme_json()
        );
        evaluate_in_page_world(&ctrl.webview, &js);
    }

    pub(super) fn is_dark_appearance(&self) -> bool {
        let appearance = self
            .ivars()
            .window
            .get()
            .map(|w| w.effectiveAppearance())
            .or_else(|| {
                MainThreadMarker::new()
                    .map(|mtm| NSApplication::sharedApplication(mtm).effectiveAppearance())
            });
        let Some(appearance) = appearance else {
            return false;
        };
        let names =
            unsafe { NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) };
        appearance
            .bestMatchFromAppearancesWithNames(&names)
            .as_deref()
            == Some(unsafe { NSAppearanceNameDarkAqua })
    }

    /// Publica o estado de saúde do motor de cálculo na barra da Central pokeAFK
    /// e na seção "Módulos de Jogo" de Ajustes (`⌘,`).
    pub(super) fn set_pokeafk_engine_status(&self, status: &str, label: &str, detail: &str) {
        let payload = json!({
            "status": status,
            "label": label,
            "detail": detail,
        });
        self.ivars().pokeafk_state.borrow_mut().engine_status = payload.clone();
        if let Some(ctrl) = self.ivars().pokeafk_hub.get() {
            if ctrl.web_ready.get() {
                if let Ok(serialized) = serde_json::to_string(&payload) {
                    let js = format!(
                        "window.pokeAfkHub && window.pokeAfkHub.setEngineStatus({serialized});"
                    );
                    evaluate_in_page_world(&ctrl.webview, &js);
                }
            }
        }
        if self.ivars().overlay.get() == MainOverlay::Settings {
            self.rebuild_settings_panel();
        }
    }

    pub(super) fn push_pokeafk_ui_state(&self) {
        let Some(ctrl) = self.ivars().pokeafk_hub.get() else {
            return;
        };
        if !ctrl.web_ready.get() {
            return;
        }
        let Some(snapshot) = self.build_pokeafk_ui_state_json() else {
            return;
        };
        if let Ok(serialized) = serde_json::to_string(&snapshot) {
            let js = format!("window.pokeAfkHub && window.pokeAfkHub.setState({serialized});");
            evaluate_in_page_world(&ctrl.webview, &js);
        }
    }

    fn push_pokeafk_toast(&self, message: &str, tone: &str, file_path: Option<&Path>) {
        let Some(ctrl) = self.ivars().pokeafk_hub.get() else {
            return;
        };
        if !ctrl.web_ready.get() {
            return;
        }
        let msg_json = serde_json::to_string(message).unwrap_or_else(|_| "\"\"".to_string());
        let tone_json = serde_json::to_string(tone).unwrap_or_else(|_| "\"info\"".to_string());
        let path_json = file_path
            .and_then(|p| p.to_str())
            .and_then(|s| serde_json::to_string(s).ok())
            .unwrap_or_else(|| "null".to_string());
        let js = format!(
            "window.pokeAfkHub && window.pokeAfkHub.showToast({msg_json}, {tone_json}, {path_json});"
        );
        evaluate_in_page_world(&ctrl.webview, &js);
    }

    fn push_pokeafk_action_result(&self, action: &str, data: &Value) {
        let Some(ctrl) = self.ivars().pokeafk_hub.get() else {
            return;
        };
        if !ctrl.web_ready.get() {
            return;
        }
        let action_json = serde_json::to_string(action).unwrap_or_else(|_| "\"\"".to_string());
        let data_json = serde_json::to_string(data).unwrap_or_else(|_| "null".to_string());
        let js = format!(
            "window.pokeAfkHub && window.pokeAfkHub.receiveActionResult({action_json}, {data_json});"
        );
        evaluate_in_page_world(&ctrl.webview, &js);
    }

    fn build_pokeafk_ui_state_json(&self) -> Option<Value> {
        let (dock_mode, diagnostic_enabled, engine_status, live_hunts) = {
            let st = self.ivars().pokeafk_state.borrow();
            (
                st.dock_mode,
                st.diagnostic_enabled,
                st.engine_status.clone(),
                st.live_hunt_tracker.active_statuses(unix_now()),
            )
        };
        let guard = self.ivars().context.borrow();
        let ctx = guard.as_ref()?;
        let groups = ctx.hub.sidebar_groups().unwrap_or_default();
        let accounts: Vec<Value> = module_accounts(&groups, GameModuleId::PokeAfk)
            .into_iter()
            .map(|acc| {
                json!({
                    "id": acc.id,
                    "account_name": acc.account_name,
                    "is_active": acc.is_active,
                    "zoom_percent": acc.zoom_percent,
                })
            })
            .collect();
        let storage = ctx.hub.storage();
        let trainer_states = storage.list_pokeafk_trainer_states().unwrap_or_default();
        let bag_states = storage.list_pokeafk_bag_states().unwrap_or_default();
        let radar_rules = storage.list_radar_rules().unwrap_or_default();
        let raw_radar_hits = storage.list_radar_hits(200).unwrap_or_default();
        let radar_hits: Vec<Value> = raw_radar_hits
            .into_iter()
            .map(|hit| {
                let (currency, current_price) = if let Some(p) = hit.price_pokedollars {
                    ("pokedollars", Some(p))
                } else if let Some(g) = hit.price_gems {
                    ("gems", Some(g))
                } else {
                    ("pokedollars", None)
                };
                let stats = current_price.and_then(|_| {
                    storage
                        .lookup_pokeafk_market_price_stats(&hit.species, hit.is_shiny, currency)
                        .ok()
                        .flatten()
                });
                let mut val = serde_json::to_value(&hit).unwrap_or_else(|_| json!({}));
                if let (Some(obj), Some(price), Some((samples, avg, min_p, median))) =
                    (val.as_object_mut(), current_price, stats)
                {
                    if samples >= 2 && median > 0 {
                        let diff_pct =
                            (((price as f64) - (median as f64)) / (median as f64)) * 100.0;
                        obj.insert("market_samples".to_string(), json!(samples));
                        obj.insert("market_avg_price".to_string(), json!(avg));
                        obj.insert("market_min_price".to_string(), json!(min_p));
                        obj.insert("market_median_price".to_string(), json!(median));
                        obj.insert("deal_pct".to_string(), json!(diff_pct.round() as i64));
                    }
                }
                val
            })
            .collect();
        let alert_prefs: crate::game_modules::pokeafk::models::PokeAfkAlertPrefs = storage
            .load_pokeafk_alert_prefs_json()
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let encounters = storage
            .query_pokeafk_encounters(&EncounterFilter {
                limit: 500,
                ..EncounterFilter::default()
            })
            .unwrap_or_default();
        let encounter_summary = storage.pokeafk_encounter_summary(None).unwrap_or_default();
        let xp_snapshots = storage
            .list_pokeafk_xp_snapshots(None, 500)
            .unwrap_or_default();
        let diagnostic_samples = storage.list_diagnostic_samples(150).unwrap_or_default();
        let farm_sessions = storage
            .list_pokeafk_farm_sessions(None, None, 300)
            .unwrap_or_default();
        let measured_hunts = storage.measured_xp_by_hunt(None).unwrap_or_default();

        let species_list: Vec<Value> = all_species()
            .iter()
            .map(|s| {
                json!({
                    "dex_id": s.dex_id,
                    "name": s.name,
                    "primary": s.primary.pt_name(),
                    "secondary": s.secondary.map(|t| t.pt_name()),
                    "region": s.region,
                })
            })
            .collect();
        let natures_list: Vec<Value> = all_natures()
            .iter()
            .map(|n| {
                json!({
                    "name_en": n.name_en,
                    "name_pt": n.name_pt,
                    "increased": n.increased.map(|s| s.pt_label()),
                    "decreased": n.decreased.map(|s| s.pt_label()),
                    "is_neutral": n.is_neutral,
                })
            })
            .collect();
        let types_list: Vec<Value> = all_types()
            .iter()
            .map(|&t| {
                json!({
                    "id": t.id(),
                    "pt_name": t.pt_name(),
                    "en_name": t.en_name(),
                    "color": t.color_hex(),
                })
            })
            .collect();

        let hunts_index: Vec<Value> =
            crate::game_modules::pokeafk::species_catalog::active_real_hunts()
                .into_iter()
                .map(|h| {
                    let s_min = scale_region_level(&h.region_id, h.min_lv);
                    let s_max = scale_region_level(&h.region_id, h.max_lv);
                    let avg_lv = ((u32::from(s_min) + u32::from(s_max)) / 2).max(1);
                    json!({
                        "id": h.id,
                        "name": h.name,
                        "region": h.region,
                        "enemy_species": h.enemy_species,
                        "level": avg_lv,
                    })
                })
                .collect();

        Some(json!({
            "dock_mode": dock_mode.as_str(),
            "diagnostic_enabled": diagnostic_enabled,
            "engine_status": engine_status,
            "accounts": accounts,
            "trainer_states": trainer_states,
            "bag_states": bag_states,
            "radar_rules": radar_rules,
            "radar_hits": radar_hits,
            "alert_prefs": alert_prefs,
            "lives": self.live_queue_ui_json(),
            "encounters": encounters,
            "encounter_summary": encounter_summary,
            "xp_snapshots": xp_snapshots,
            "diagnostic_samples": diagnostic_samples,
            "farm_sessions": farm_sessions,
            "measured_hunts": measured_hunts,
            "live_hunts": live_hunts,
            "catalog_meta": {
                "species": species_list,
                "moves": all_known_move_names(),
                "hunts_index": hunts_index,
                "natures": natures_list,
                "types": types_list,
                "regions": available_regions(),
                "passes": available_passes(),
                "type_matrix": full_type_matrix(),
            },
        }))
    }

    /// Entrada dinâmica da Central pokeAFK para a seção "Módulos de Jogo" em Ajustes (`⌘,`).
    pub(super) fn pokeafk_settings_entry(&self) -> GameModuleSettingsEntry {
        let (diag_enabled, engine_label) = {
            let st = self.ivars().pokeafk_state.borrow();
            let lbl = st
                .engine_status
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("Motor: aguardando Fase 4")
                .to_string();
            (st.diagnostic_enabled, lbl)
        };
        let (acc_total, acc_active, rules_count, encounters_count, diag_count) = {
            let guard = self.ivars().context.borrow();
            if let Some(ctx) = guard.as_ref() {
                let groups = ctx.hub.sidebar_groups().unwrap_or_default();
                let accs = module_accounts(&groups, GameModuleId::PokeAfk);
                let active = accs.iter().filter(|a| a.is_active).count();
                let st = ctx.hub.storage();
                let rules = st.list_radar_rules().map(|v| v.len()).unwrap_or(0);
                let encs = st
                    .pokeafk_encounter_summary(None)
                    .map(|s| s.total)
                    .unwrap_or(0);
                let diag = st
                    .list_diagnostic_samples(500)
                    .map(|v| v.len())
                    .unwrap_or(0);
                (accs.len(), active, rules, encs, diag)
            } else {
                (0, 0, 0, 0, 0)
            }
        };

        let status = if acc_total == 0 {
            "Inativo (sem conta pokeafk.io)".to_string()
        } else {
            format!("Monitorando {acc_active}/{acc_total} conta(s)")
        };
        let diag_str = if diag_enabled {
            format!("Ativado ({diag_count} amostras)")
        } else {
            "Desativado".to_string()
        };
        GameModuleSettingsEntry {
            title: "Central pokeAFK (pokeafk.io)".to_string(),
            status,
            description: format!(
                "Ponte estritamente passiva · {rules_count} regra(s) no Radar · {encounters_count} encontro(s) no Histórico · Diagnóstico sanitizado: {diag_str} · {engine_label}."
            ),
        }
    }

    // -----------------------------------------------------------------------
    // Ponte Passiva: mensagens vindas das WKWebViews `pokeafk.io`

    pub(super) fn push_pokeafk_diagnostic_to_game_webviews(&self, enabled: bool) {
        let js = build_set_diagnostic_js(enabled);
        let pokeafk_ids = self.pokeafk_account_ids();
        let webviews = self.ivars().webviews.borrow();
        for id in pokeafk_ids {
            if let Some(entry) = webviews.get(&id) {
                evaluate_in_page_world(&entry.webview, &js);
            }
        }
    }

    pub(super) fn trigger_pokeafk_passive_inspect_now(&self) {
        let js = build_inspect_now_js();
        let pokeafk_ids = self.pokeafk_account_ids();
        let webviews = self.ivars().webviews.borrow();
        for id in pokeafk_ids {
            if let Some(entry) = webviews.get(&id) {
                evaluate_in_page_world(&entry.webview, js);
            }
        }
    }

    fn pokeafk_account_ids(&self) -> Vec<Uuid> {
        let guard = self.ivars().context.borrow();
        let Some(ctx) = guard.as_ref() else {
            return Vec::new();
        };
        let groups = ctx.hub.sidebar_groups().unwrap_or_default();
        module_accounts(&groups, GameModuleId::PokeAfk)
            .into_iter()
            .map(|a| a.id)
            .collect()
    }

    pub(super) fn handle_pokeafk_game_message(&self, account_id: Uuid, raw_body: &str) {
        if self.ivars().is_terminating.get() {
            return;
        }
        // Segurança extra: garante que a conta pertence realmente a `pokeafk.io`.
        let is_pokeafk = self
            .group_key_for_account(account_id)
            .and_then(|k| module_for_group_key(&k))
            == Some(GameModuleId::PokeAfk);
        if !is_pokeafk {
            return;
        }

        if let Some(reading) = parse_monitor_reading(raw_body) {
            self.record_monitor_reading(account_id, reading);
            return;
        }

        let Some(update) = parse_incoming_payload(raw_body) else {
            return;
        };
        let now = unix_now();
        let diagnostic_enabled = self.ivars().pokeafk_state.borrow().diagnostic_enabled;
        let mut ui_dirty = false;
        let mut pending_notifications: Vec<NotificationRequest> = Vec::new();

        let (account_name, data_store_uuid) = {
            let guard = self.ivars().context.borrow();
            guard
                .as_ref()
                .and_then(|ctx| ctx.hub.find_account(account_id).ok().flatten())
                .map(|acc| (acc.account_name, Some(acc.data_store_uuid)))
                .unwrap_or_else(|| ("Conta pokeAFK".to_string(), None))
        };

        // 1. Modo Diagnóstico Local Sanitizado
        if diagnostic_enabled {
            let sanitized_json = serde_json::to_string(&update.sanitized_payload)
                .unwrap_or_else(|_| "{}".to_string());
            if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                let _ = ctx
                    .hub
                    .storage_mut()
                    .insert_diagnostic_sample(&NewDiagnosticSample {
                        account_id,
                        transport: update.transport.clone(),
                        event_name: update.event_name.clone(),
                        sanitized_schema_json: sanitized_json,
                        captured_at: now,
                    });
                ui_dirty = true;
            }
        }

        // 2. Estado do treinador / Time / PC / Hunt atual + rastreador "Caçando agora" (≥ 5 min -> Medido)
        if update.trainer_patch.is_some()
            || update.party.is_some()
            || update.pc.is_some()
            || update.current_hunt.is_some()
        {
            if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                let existing = ctx
                    .hub
                    .storage()
                    .load_pokeafk_trainer_state(account_id)
                    .ok()
                    .flatten();
                if let Some(merged) = merge_trainer_state(existing, account_id, &update, now) {
                    if ctx
                        .hub
                        .storage_mut()
                        .upsert_pokeafk_trainer_state(&merged)
                        .is_ok()
                    {
                        ui_dirty = true;
                    }
                    if let Some(hunt) = merged
                        .current_hunt
                        .as_ref()
                        .filter(|_| update.current_hunt.is_some())
                    {
                        let lead_mon = merged.party.first();
                        let lead_spec =
                            lead_mon.map(|p| PokemonSimSpec::from_snapshot(p, merged.vip_active));
                        let lead_build = lead_mon.map(|p| format!("{} · Lv{}", p.species, p.level));
                        let model_xp =
                            estimate_model_xp_for_hunt(&hunt.hunt_name, lead_spec.as_ref());
                        let promoted = self
                            .ivars()
                            .pokeafk_state
                            .borrow_mut()
                            .live_hunt_tracker
                            .on_hunt_update_with_build(account_id, hunt, now, model_xp, lead_build);
                        if let Some(session) = promoted {
                            if ctx
                                .hub
                                .storage_mut()
                                .insert_pokeafk_farm_session(&session)
                                .is_ok()
                            {
                                ui_dirty = true;
                            }
                        }
                    }
                }
            }
        }

        // 2b. Estado da Bolsa e moedas do HUD (₽, gemas, diamantes, itens visíveis) + Alertas de recursos
        if let Some(ref bag_patch) = update.bag_patch {
            let mut merged_bag_for_alerts = None;
            let mut alert_prefs =
                crate::game_modules::pokeafk::models::PokeAfkAlertPrefs::default();
            if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                let existing = ctx
                    .hub
                    .storage()
                    .load_pokeafk_bag_state(account_id)
                    .ok()
                    .flatten();
                let merged = merge_bag_state(existing, account_id, bag_patch, now);
                if ctx
                    .hub
                    .storage_mut()
                    .upsert_pokeafk_bag_state(&merged)
                    .is_ok()
                {
                    ui_dirty = true;
                }
                if let Ok(Some(raw)) = ctx.hub.storage().load_pokeafk_alert_prefs_json() {
                    if let Ok(parsed) = serde_json::from_str(&raw) {
                        alert_prefs = parsed;
                    }
                }
                merged_bag_for_alerts = Some(merged);
            }
            // Só dispara alerta de estoque baixo se a Bolsa já teve itens lidos (evita falso positivo).
            if alert_prefs.enabled {
                if let Some(bag) = merged_bag_for_alerts.filter(|b| !b.items.is_empty()) {
                    let total_potions = bag.potions();
                    let total_balls = bag.pokeballs();
                    let checks = [
                        (
                            alert_prefs.min_potions > 0 && total_potions < alert_prefs.min_potions,
                            "low_potions",
                            format!("Poções baixas ({total_potions})"),
                            format!(
                                "Conta “{account_name}” está com apenas {total_potions} poções (mínimo configurado: {}).",
                                alert_prefs.min_potions
                            ),
                        ),
                        (
                            alert_prefs.min_pokeballs > 0 && total_balls < alert_prefs.min_pokeballs,
                            "low_balls",
                            format!("Pokébolas baixas ({total_balls})"),
                            format!(
                                "Conta “{account_name}” está com apenas {total_balls} Pokébolas (mínimo configurado: {}).",
                                alert_prefs.min_pokeballs
                            ),
                        ),
                    ];
                    for (triggered, key, title, body) in checks {
                        if !triggered {
                            continue;
                        }
                        let dedup_key = format!("{account_id}:{key}");
                        let should_fire = {
                            let mut st = self.ivars().pokeafk_state.borrow_mut();
                            let ok = st
                                .recent_resource_alert_dedup
                                .get(&dedup_key)
                                .is_none_or(|prev| now - *prev >= 900);
                            if ok {
                                st.recent_resource_alert_dedup.insert(dedup_key, now);
                                st.last_alert_summary = Some(format!("{title} · {account_name}"));
                            }
                            ok
                        };
                        if should_fire {
                            pending_notifications.push(NotificationRequest {
                                account_id: Some(account_id),
                                game_name: "pokeAFK".to_string(),
                                account_name: account_name.clone(),
                                data_store_uuid,
                                kind: NotificationKind::RadarAlert,
                                sound_kind: AlertSoundKind::Radar,
                                title,
                                subtitle: format!("Bolsa pokeAFK · {account_name}"),
                                body,
                                created_at: now,
                            });
                        }
                    }
                }
            }
        }

        // 3. Snapshot de XP (com throttle para não gerar spam no SQLite)
        if let Some(xp_sample) = &update.xp_sample {
            let should_record = {
                let st = self.ivars().pokeafk_state.borrow();
                match st.last_xp_snapshot_at.get(&account_id) {
                    None => true,
                    Some(&(last_ts, last_xp)) => {
                        (now - last_ts >= 60)
                            || (xp_sample.trainer_xp != last_xp && now - last_ts >= 15)
                    }
                }
            };
            if should_record {
                if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                    if ctx
                        .hub
                        .storage_mut()
                        .insert_pokeafk_xp_snapshot(&NewXpSnapshot {
                            account_id,
                            trainer_level: xp_sample.trainer_level,
                            trainer_xp: xp_sample.trainer_xp,
                            hunt_name: xp_sample.hunt_name.clone(),
                            measured_xp_per_hour: xp_sample.measured_xp_per_hour,
                            recorded_at: now,
                        })
                        .is_ok()
                    {
                        self.ivars()
                            .pokeafk_state
                            .borrow_mut()
                            .last_xp_snapshot_at
                            .insert(account_id, (now, xp_sample.trainer_xp));
                        ui_dirty = true;
                    }
                }
            }
        }

        // 4. Encontros (Capturas / Fugas / Shinies) + Alerta Shiny
        for enc in &update.encounters {
            let dedup_key = format!(
                "{}:{}:{}",
                account_id,
                enc.kind.as_str(),
                enc.species.to_ascii_lowercase()
            );
            let is_dup = {
                let mut st = self.ivars().pokeafk_state.borrow_mut();
                let dup = st
                    .recent_encounter_dedup
                    .get(&dedup_key)
                    .is_some_and(|prev| now - *prev < 10);
                if !dup {
                    st.recent_encounter_dedup.insert(dedup_key, now);
                }
                dup
            };
            if is_dup {
                continue;
            }
            if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                if ctx
                    .hub
                    .storage_mut()
                    .insert_pokeafk_encounter(&NewEncounterRecord {
                        account_id,
                        kind: enc.kind,
                        species: enc.species.clone(),
                        level: enc.level,
                        iv_pct: enc.iv_pct,
                        nature: enc.nature.clone(),
                        ball: enc.ball.clone(),
                        location: enc.location.clone(),
                        is_shiny: enc.is_shiny,
                        raw_meta_json: enc.raw_meta_json.clone(),
                        occurred_at: now,
                    })
                    .is_ok()
                {
                    ui_dirty = true;
                }
            }

            if enc.is_shiny || enc.kind == EncounterKind::Shiny {
                let lvl_str = enc.level.map(|l| format!(" Nv. {l}")).unwrap_or_default();
                let loc_str = enc
                    .location
                    .as_deref()
                    .map(|loc| format!(" em {loc}"))
                    .unwrap_or_default();
                self.ivars().pokeafk_state.borrow_mut().last_alert_summary =
                    Some(format!("★ {}{lvl_str} · {account_name}", enc.species));
                pending_notifications.push(NotificationRequest {
                    account_id: Some(account_id),
                    game_name: "pokeAFK".to_string(),
                    account_name: account_name.clone(),
                    data_store_uuid,
                    kind: NotificationKind::ShinyAlert,
                    sound_kind: AlertSoundKind::Shiny,
                    title: format!("★ Shiny encontrado: {}{lvl_str}", enc.species),
                    subtitle: format!("pokeAFK · {account_name}"),
                    body: format!(
                        "{}{lvl_str}{loc_str} na conta “{account_name}”. Clique para focar a aba.",
                        enc.species
                    ),
                    created_at: now,
                });
            }
        }

        // 5. Radar passivo do Mercado + Histórico de preços + Alerta Radar
        if !update.market_listings.is_empty() {
            // Registra preços observados no Mercado para cálculo de mediana/média do Radar.
            if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                for listing in &update.market_listings {
                    let Some(listing_id) = listing.listing_id.as_deref() else {
                        continue;
                    };
                    if let Some(p) = listing.price_pokedollars {
                        let _ = ctx.hub.storage_mut().record_pokeafk_market_price(
                            listing_id,
                            &listing.species,
                            listing.is_shiny,
                            "pokedollars",
                            p,
                            listing.level.and_then(|l| u16::try_from(l).ok()),
                            listing.iv_pct,
                            now,
                        );
                    }
                    if let Some(g) = listing.price_gems {
                        let _ = ctx.hub.storage_mut().record_pokeafk_market_price(
                            listing_id,
                            &listing.species,
                            listing.is_shiny,
                            "gems",
                            g,
                            listing.level.and_then(|l| u16::try_from(l).ok()),
                            listing.iv_pct,
                            now,
                        );
                    }
                }
            }
            let rules = {
                let guard = self.ivars().context.borrow();
                guard
                    .as_ref()
                    .and_then(|ctx| ctx.hub.storage().list_radar_rules().ok())
                    .unwrap_or_default()
            };
            if !rules.is_empty() {
                let matches = {
                    let mut st = self.ivars().pokeafk_state.borrow_mut();
                    evaluate_listings(
                        account_id,
                        &update.market_listings,
                        &rules,
                        &mut st.recent_radar_fingerprints,
                    )
                };
                for matched in matches {
                    let inserted = {
                        let mut guard = self.ivars().context.borrow_mut();
                        guard
                            .as_mut()
                            .and_then(|ctx| {
                                ctx.hub
                                    .storage_mut()
                                    .insert_radar_hit_if_new(&NewRadarHit {
                                        rule_id: matched.rule.id,
                                        account_id,
                                        species: matched.listing.species.clone(),
                                        level: matched.listing.level,
                                        iv_pct: matched.listing.iv_pct,
                                        is_shiny: matched.listing.is_shiny,
                                        price_pokedollars: matched.listing.price_pokedollars,
                                        price_gems: matched.listing.price_gems,
                                        seller: matched.listing.seller.clone(),
                                        listing_fingerprint: matched.fingerprint.clone(),
                                        seen_at: now,
                                    })
                                    .ok()
                                    .flatten()
                            })
                            .is_some()
                    };
                    if inserted {
                        ui_dirty = true;
                        let price_txt = format_listing_price(
                            matched.listing.price_pokedollars,
                            matched.listing.price_gems,
                        );
                        let shiny_prefix = if matched.listing.is_shiny {
                            "★ Shiny "
                        } else {
                            ""
                        };
                        pending_notifications.push(NotificationRequest {
                            account_id: Some(account_id),
                            game_name: "pokeAFK".to_string(),
                            account_name: account_name.clone(),
                            data_store_uuid,
                            kind: NotificationKind::RadarAlert,
                            sound_kind: AlertSoundKind::Radar,
                            title: format!(
                                "Radar: {shiny_prefix}{} por {price_txt}",
                                matched.listing.species
                            ),
                            subtitle: format!("{} · {account_name}", matched.rule.name),
                            body: format!(
                                "Regra “{}” encontrou {shiny_prefix}{} ({price_txt}) na conta “{account_name}”. Clique para focar.",
                                matched.rule.name, matched.listing.species
                            ),
                            created_at: now,
                        });
                    }
                }
            }
        }

        if !pending_notifications.is_empty() {
            if let Some(notifier) = self.ivars().notifier.borrow_mut().as_mut() {
                for req in &pending_notifications {
                    let _ = notifier.dispatch(req);
                }
            }
        }

        if ui_dirty {
            if self.is_pokeafk_hub_open() {
                self.push_pokeafk_ui_state();
            }
            if self.ivars().overlay.get() == MainOverlay::Settings {
                self.rebuild_settings_panel();
            }
        }
    }

    // -----------------------------------------------------------------------
    // Ações vindas da UI embarcada (`idleHubPokeAfkUi`)

    pub(super) fn handle_pokeafk_ui_raw_message(&self, raw: &str) {
        if self.ivars().is_terminating.get() {
            return;
        }
        let Ok(parsed) = serde_json::from_str::<Value>(raw) else {
            return;
        };
        let Some(action) = parsed.get("action").and_then(Value::as_str) else {
            return;
        };
        let payload = parsed.get("payload").cloned().unwrap_or(Value::Null);

        match action {
            "ready" => {
                if let Some(ctrl) = self.ivars().pokeafk_hub.get() {
                    ctrl.web_ready.set(true);
                }
                self.sync_pokeafk_theme();
                self.push_pokeafk_ui_state();
            }
            monitor if monitor.starts_with("monitor_") => {
                self.handle_hunt_monitor_action(monitor, &payload);
            }
            live if live.starts_with("live_") => {
                if let Err(message) = self.handle_live_queue_action(live, &payload) {
                    self.push_pokeafk_toast(&message, "error", None);
                }
                self.push_pokeafk_ui_state();
            }
            "toggle_dock_mode" => {
                self.toggle_pokeafk_dock_mode();
            }
            "close_hub" => {
                self.close_pokeafk_hub();
            }
            "focus_account" => {
                if let Some(acc_id) = payload
                    .get("account_id")
                    .and_then(Value::as_str)
                    .and_then(|s| Uuid::parse_str(s).ok())
                {
                    if self.ivars().overlay.get() == MainOverlay::PokeAfk {
                        self.leave_info_panel();
                    }
                    let _ = self.select_or_activate_account(acc_id);
                }
            }
            "upsert_radar_rule" => {
                self.handle_ui_upsert_radar_rule(&payload);
            }
            "toggle_radar_rule" => {
                if let (Some(id), Some(enabled)) = (
                    payload
                        .get("id")
                        .and_then(Value::as_str)
                        .and_then(|s| Uuid::parse_str(s).ok()),
                    payload.get("enabled").and_then(Value::as_bool),
                ) {
                    if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                        let _ = ctx.hub.storage_mut().set_radar_rule_enabled(id, enabled);
                    }
                    self.push_pokeafk_ui_state();
                }
            }
            "delete_radar_rule" => {
                if let Some(id) = payload
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(|s| Uuid::parse_str(s).ok())
                {
                    if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                        let _ = ctx.hub.storage_mut().delete_radar_rule(id);
                    }
                    self.push_pokeafk_ui_state();
                    self.push_pokeafk_toast("Regra do Radar excluída.", "info", None);
                }
            }
            "clear_radar_hits" => {
                if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                    let _ = ctx.hub.storage_mut().clear_radar_hits();
                }
                self.ivars()
                    .pokeafk_state
                    .borrow_mut()
                    .recent_radar_fingerprints
                    .clear();
                self.push_pokeafk_ui_state();
                self.push_pokeafk_toast("Alertas recentes do Radar limpos.", "info", None);
            }
            "save_alert_prefs" => {
                let prefs = crate::game_modules::pokeafk::models::PokeAfkAlertPrefs {
                    enabled: payload
                        .get("enabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                    min_potions: payload
                        .get("min_potions")
                        .and_then(Value::as_u64)
                        .unwrap_or(50),
                    min_pokeballs: payload
                        .get("min_pokeballs")
                        .and_then(Value::as_u64)
                        .unwrap_or(30),
                    max_faint_streak: payload
                        .get("max_faint_streak")
                        .and_then(Value::as_u64)
                        .unwrap_or(3) as u32,
                    boost_ending_mins: payload
                        .get("boost_ending_mins")
                        .and_then(Value::as_u64)
                        .unwrap_or(15) as u32,
                };
                if let Ok(serialized) = serde_json::to_string(&prefs) {
                    if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                        let _ = ctx
                            .hub
                            .storage_mut()
                            .save_pokeafk_alert_prefs_json(&serialized);
                    }
                }
                self.push_pokeafk_ui_state();
                self.push_pokeafk_toast(
                    "Alertas de recursos e sobrevivência salvos.",
                    "success",
                    None,
                );
            }
            "set_diagnostic_enabled" => {
                let enabled = payload
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.ivars().pokeafk_state.borrow_mut().diagnostic_enabled = enabled;
                if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                    let _ = ctx
                        .hub
                        .storage_mut()
                        .set_pokeafk_diagnostic_enabled(enabled);
                }
                self.push_pokeafk_diagnostic_to_game_webviews(enabled);
                self.push_pokeafk_ui_state();
                if self.ivars().overlay.get() == MainOverlay::Settings {
                    self.rebuild_settings_panel();
                }
                self.push_pokeafk_toast(
                    if enabled {
                        "Modo Diagnóstico Sanitizado ativado nas contas pokeafk.io."
                    } else {
                        "Modo Diagnóstico Sanitizado desativado."
                    },
                    "info",
                    None,
                );
            }
            "inspect_now" => {
                self.trigger_pokeafk_passive_inspect_now();
                self.push_pokeafk_toast(
                    "Inspeção passiva solicitada às contas pokeafk.io abertas.",
                    "info",
                    None,
                );
            }
            "clear_diagnostic_samples" => {
                if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                    let _ = ctx.hub.storage_mut().clear_diagnostic_samples();
                }
                self.push_pokeafk_ui_state();
                self.push_pokeafk_toast("Amostras de diagnóstico limpas.", "info", None);
            }
            "export_csv" => {
                self.handle_ui_export_csv(&payload);
            }
            "export_backup_json" => {
                self.handle_ui_export_backup_json();
            }
            "export_diagnostic_json" => {
                self.handle_ui_export_diagnostic_json();
            }
            "import_backup_json" => {
                if let Some(raw_json) = payload.get("json").and_then(Value::as_str) {
                    self.handle_ui_import_backup_json(raw_json);
                }
            }
            "pick_restore_file" => {
                self.handle_ui_pick_restore_file();
            }
            "reveal_in_finder" => {
                if let Some(path) = payload.get("path").and_then(Value::as_str) {
                    let _ = Command::new("open").arg("-R").arg(path).spawn();
                }
            }
            // Fase 4 / 2.5.5: Motor de Cálculo + Hunts + Calculadora + Farm XP + Guia
            "hunts_simulate" => {
                self.handle_ui_hunts_simulate(&payload);
            }
            "hunts_perfect_moveset" => {
                self.handle_ui_hunts_perfect_moveset(&payload);
            }
            "hunts_compare_all" => {
                self.handle_ui_hunts_compare_all(&payload);
            }
            "hunts_simulate_route" => {
                self.handle_ui_hunts_simulate_route(&payload);
            }
            "calc_compare" => {
                self.handle_ui_calc_compare(&payload);
            }
            "calc_pokemon_rankings" => {
                self.handle_ui_calc_pokemon_rankings(&payload);
            }
            "farm_xp_parse_analyzer" => {
                self.handle_ui_farm_xp_parse_analyzer(&payload);
            }
            "farm_xp_save_session" => {
                self.handle_ui_farm_xp_save_session(&payload);
            }
            "farm_xp_delete_session" => {
                self.handle_ui_farm_xp_delete_session(&payload);
            }
            "guide_tier_list" => {
                self.handle_ui_guide_tier_list(&payload);
            }
            "guide_type_calc" => {
                self.handle_ui_guide_type_calc(&payload);
            }
            "engine_revalidate" => {
                self.ensure_pokeafk_engine_loaded(true);
                self.push_pokeafk_toast(
                    "Revalidando motor de cálculo contra pokeafk.io (modo headless sem login)…",
                    "info",
                    None,
                );
            }
            other => {
                eprintln!("[idle-hub] ação Central pokeAFK não mapeada: {other}");
            }
        }
    }

    fn handle_ui_hunts_simulate(&self, payload: &Value) {
        let spec = parse_pokemon_spec_from_json(payload.get("pokemon").unwrap_or(payload));
        let filters = parse_hunt_filters_from_json(payload.get("filters").unwrap_or(&Value::Null));
        let account_filter = payload
            .get("account_id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok());
        let measured = {
            let guard = self.ivars().context.borrow();
            guard
                .as_ref()
                .and_then(|ctx| ctx.hub.storage().measured_xp_by_hunt(account_filter).ok())
                .unwrap_or_default()
        };
        let response = simulate_hunts(
            &HuntSimRequest {
                pokemon: spec,
                filters,
            },
            &measured,
        );
        if let Ok(val) = serde_json::to_value(&response) {
            self.push_pokeafk_action_result("hunts_simulate", &val);
        }
    }

    fn handle_ui_hunts_perfect_moveset(&self, payload: &Value) {
        let species_raw = payload
            .get("species")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Blastoise");
        let level = payload
            .get("level")
            .and_then(Value::as_u64)
            .map(|v| v.clamp(1, 1000) as u16)
            .unwrap_or(100);
        if let Some((species, moves, nature)) = perfect_moveset_for_species_name(species_raw, level)
        {
            self.push_pokeafk_action_result(
                "hunts_perfect_moveset",
                &json!({
                    "species": species,
                    "level": level,
                    "moves": moves,
                    "recommended_nature": nature,
                }),
            );
        }
    }

    fn handle_ui_hunts_compare_all(&self, payload: &Value) {
        let filters = parse_hunt_filters_from_json(payload.get("filters").unwrap_or(&Value::Null));
        let account_filter = payload
            .get("account_id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok());

        let trainers_with_measured = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            let st = ctx.hub.storage();
            let states = st.list_pokeafk_trainer_states().unwrap_or_default();
            let mut out = Vec::new();
            for trainer in states {
                if let Some(filter_id) = account_filter {
                    if trainer.account_id != filter_id {
                        continue;
                    }
                }
                let meas = st
                    .measured_xp_by_hunt(Some(trainer.account_id))
                    .unwrap_or_default();
                out.push((trainer, meas));
            }
            out
        };

        let mut rows: Vec<Value> = Vec::new();
        for (trainer, measured) in trainers_with_measured {
            for item in compare_all_trainer_pokemon(&trainer, &filters, &measured) {
                if let Ok(mut v) = serde_json::to_value(&item) {
                    if let Some(obj) = v.as_object_mut() {
                        obj.insert("account_id".to_string(), json!(trainer.account_id));
                    }
                    rows.push(v);
                }
            }
        }
        rows.sort_by(|a, b| {
            let xa = a
                .get("effective_xp_per_hour")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let xb = b
                .get("effective_xp_per_hour")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            xb.total_cmp(&xa)
        });
        self.push_pokeafk_action_result("hunts_compare_all", &json!({ "rows": rows }));
    }

    fn handle_ui_hunts_simulate_route(&self, payload: &Value) {
        let hunt_id = payload.get("hunt_id").and_then(Value::as_str).unwrap_or("");
        let spec = parse_pokemon_spec_from_json(payload.get("pokemon").unwrap_or(&Value::Null));
        let filters = parse_hunt_filters_from_json(payload.get("filters").unwrap_or(&Value::Null));
        let account_filter = payload
            .get("account_id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok());
        let (trainers, measured) = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            let st = ctx.hub.storage();
            let states = st.list_pokeafk_trainer_states().unwrap_or_default();
            let meas = st.measured_xp_by_hunt(account_filter).unwrap_or_default();
            (states, meas)
        };
        let mut owned_refs: Vec<(&crate::game_modules::pokeafk::models::PokemonSnapshot, bool)> =
            Vec::new();
        for tr in &trainers {
            if let Some(fid) = account_filter {
                if tr.account_id != fid {
                    continue;
                }
            }
            for p in tr.party.iter().chain(tr.pc.iter()) {
                owned_refs.push((p, tr.vip_active));
            }
        }
        let resp = simulate_route_comparison(hunt_id, &spec, &owned_refs, &filters, &measured);
        if let Ok(val) = serde_json::to_value(&resp) {
            self.push_pokeafk_action_result("hunts_simulate_route", &val);
        }
    }

    fn handle_ui_calc_pokemon_rankings(&self, payload: &Value) {
        let species = payload
            .get("species")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Tyranitar");
        let preset_raw = payload
            .get("preset")
            .and_then(Value::as_str)
            .unwrap_or("lv450_sinnoh");
        let preset = TierListPreset::parse(preset_raw);
        let bonus = payload
            .get("xp_bonus_mult")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v > 0.1)
            .unwrap_or(1.0);
        let resp = compute_calc_rankings(species, preset, bonus);
        if let Ok(val) = serde_json::to_value(&resp) {
            self.push_pokeafk_action_result("calc_pokemon_rankings", &val);
        }
    }

    fn handle_ui_calc_compare(&self, payload: &Value) {
        let left = parse_pokemon_spec_from_json(payload.get("left").unwrap_or(&Value::Null));
        let right = parse_pokemon_spec_from_json(payload.get("right").unwrap_or(&Value::Null));
        let filters = parse_hunt_filters_from_json(payload.get("filters").unwrap_or(&Value::Null));
        // Comparação A × B avalia o desempenho teórico dos dois Pokémon sem distorção
        // por sessões medidas gravadas com outros Pokémon/contas.
        let result = compare_two_pokemon(&left, &right, &filters, &HashMap::new());
        if let Ok(val) = serde_json::to_value(&result) {
            self.push_pokeafk_action_result("calc_compare", &val);
        }
    }

    fn handle_ui_farm_xp_parse_analyzer(&self, payload: &Value) {
        let raw = payload.get("text").and_then(Value::as_str).unwrap_or("");
        match parse_analyzer_text(raw) {
            Ok(report) => {
                let model_xp = payload
                    .get("model_xp_per_hour")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .or_else(|| estimate_model_xp_for_hunt(&report.hunt_name, None));
                let metrics = compute_farm_metrics(
                    report.active_minutes,
                    report.idle_minutes,
                    report.kills,
                    report.faints,
                    report.total_xp,
                    model_xp,
                );
                self.push_pokeafk_action_result(
                    "farm_xp_parse_analyzer",
                    &json!({
                        "ok": true,
                        "report": report,
                        "metrics": metrics,
                    }),
                );
            }
            Err(err) => {
                self.push_pokeafk_action_result(
                    "farm_xp_parse_analyzer",
                    &json!({
                        "ok": false,
                        "error": err,
                    }),
                );
                self.push_pokeafk_toast(&err, "error", None);
            }
        }
    }

    fn handle_ui_farm_xp_save_session(&self, payload: &Value) {
        let hunt_name = payload
            .get("hunt_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Hunt manual")
            .to_string();
        let active_minutes = payload
            .get("active_minutes")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0);
        let idle_minutes = payload
            .get("idle_minutes")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0);
        let kills = payload.get("kills").and_then(Value::as_u64).unwrap_or(0);
        let faints = payload.get("faints").and_then(Value::as_u64).unwrap_or(0);
        let total_xp = payload
            .get("total_xp")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0);

        if active_minutes <= 0.0 && total_xp <= 0.0 {
            self.push_pokeafk_toast(
                "Informe ao menos os minutos ativos e o XP ganho para salvar a sessão.",
                "error",
                None,
            );
            return;
        }

        let source = payload
            .get("source")
            .and_then(Value::as_str)
            .and_then(|s| FarmSessionSource::parse(s).ok())
            .unwrap_or(FarmSessionSource::Manual);
        let account_id = payload
            .get("account_id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok());
        let model_xp = payload
            .get("model_xp_per_hour")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0)
            .or_else(|| estimate_model_xp_for_hunt(&hunt_name, None));
        let notes = payload
            .get("notes")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let pokemon_build = payload
            .get("pokemon_build")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let pokemon_xp = payload
            .get("pokemon_xp")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0);

        let metrics = compute_farm_metrics(
            active_minutes,
            idle_minutes,
            kills,
            faints,
            total_xp,
            model_xp,
        );
        let now = unix_now();
        let duration_secs = ((metrics.total_minutes * 60.0).round() as i64).max(1);
        let session = FarmSession {
            id: Uuid::new_v4(),
            account_id,
            hunt_name: hunt_name.clone(),
            source,
            active_minutes: metrics.active_minutes,
            idle_minutes: metrics.idle_minutes,
            kills,
            faints,
            total_xp: metrics.total_xp,
            xp_per_hour_active: metrics.xp_per_hour_active,
            xp_per_hour_real: metrics.xp_per_hour_real,
            model_xp_per_hour: metrics.model_xp_per_hour,
            notes,
            pokemon_build,
            pokemon_xp,
            started_at: now - duration_secs,
            ended_at: now,
        };

        let result = {
            let mut guard = self.ivars().context.borrow_mut();
            guard
                .as_mut()
                .map(|ctx| ctx.hub.storage_mut().insert_pokeafk_farm_session(&session))
        };
        match result {
            Some(Ok(())) => {
                self.push_pokeafk_ui_state();
                self.push_pokeafk_action_result(
                    "farm_xp_save_session",
                    &json!({ "ok": true, "session": session, "metrics": metrics }),
                );
                let measured_note = if metrics.active_minutes >= 5.0 {
                    " (disponível na coluna Medido de Hunts!)"
                } else {
                    ""
                };
                self.push_pokeafk_toast(
                    &format!("Sessão de Farm XP salva para “{hunt_name}”{measured_note}"),
                    "success",
                    None,
                );
            }
            Some(Err(err)) => {
                self.push_pokeafk_toast(
                    &format!("Erro ao salvar sessão de Farm XP: {err}"),
                    "error",
                    None,
                );
            }
            None => {}
        }
    }

    fn handle_ui_farm_xp_delete_session(&self, payload: &Value) {
        let Some(id) = payload
            .get("id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok())
        else {
            return;
        };
        if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
            let _ = ctx.hub.storage_mut().delete_pokeafk_farm_session(id);
        }
        self.push_pokeafk_ui_state();
        self.push_pokeafk_toast("Sessão de Farm XP removida.", "info", None);
    }

    fn handle_ui_guide_tier_list(&self, payload: &Value) {
        let mode = payload
            .get("mode")
            .and_then(Value::as_str)
            .map(TierListMode::parse)
            .unwrap_or(TierListMode::FarmXp);
        let preset = if let Some(raw_preset) = payload.get("preset").and_then(Value::as_str) {
            TierListPreset::parse(raw_preset)
        } else {
            let level = payload.get("level").and_then(Value::as_u64).unwrap_or(100);
            if level <= 115 {
                TierListPreset::Lv100KantoJohto
            } else if level <= 250 {
                TierListPreset::Lv150Hoenn
            } else if level <= 400 {
                TierListPreset::Lv350Outland
            } else {
                TierListPreset::Lv450Sinnoh
            }
        };
        let final_forms_only = payload
            .get("final_forms_only")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let show_legendaries = payload
            .get("show_legendaries")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let req = TierListRequest {
            mode,
            preset,
            final_forms_only,
            show_legendaries,
        };
        let entries = generate_tier_list_v2(&req);
        self.push_pokeafk_action_result(
            "guide_tier_list",
            &json!({
                "mode": req.mode.as_str(),
                "preset": req.preset.as_str(),
                "level": req.preset.level(),
                "final_forms_only": req.final_forms_only,
                "show_legendaries": req.show_legendaries,
                "total": entries.len(),
                "entries": entries,
            }),
        );
    }

    fn handle_ui_guide_type_calc(&self, payload: &Value) {
        let primary = payload
            .get("primary")
            .and_then(Value::as_str)
            .and_then(parse_type)
            .unwrap_or(PokemonType::Water);
        let secondary = payload
            .get("secondary")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .and_then(parse_type);
        let attack = payload
            .get("attack")
            .and_then(Value::as_str)
            .and_then(parse_type)
            .unwrap_or(primary);

        let defense = defense_matchups(primary, secondary);
        let offense = attack_matchups(attack);
        self.push_pokeafk_action_result(
            "guide_type_calc",
            &json!({
                "defense": defense,
                "offense": offense,
            }),
        );
    }

    fn handle_ui_upsert_radar_rule(&self, payload: &Value) {
        let Some(name) = payload
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            self.push_pokeafk_toast("Informe um nome para a regra do Radar.", "error", None);
            return;
        };
        let now = unix_now();
        let existing_id = payload
            .get("id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok());
        let id = existing_id.unwrap_or_else(Uuid::new_v4);
        let rule = RadarRule {
            id,
            name: name.to_string(),
            species_filter: payload
                .get("species_filter")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            shiny_only: payload
                .get("shiny_only")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            max_price_pokedollars: payload.get("max_price_pokedollars").and_then(Value::as_u64),
            max_price_gems: payload.get("max_price_gems").and_then(Value::as_u64),
            min_iv: payload
                .get("min_iv")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite()),
            min_level: payload
                .get("min_level")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok()),
            enabled: true,
            created_at: now,
            updated_at: now,
        };
        let result = {
            let mut guard = self.ivars().context.borrow_mut();
            guard
                .as_mut()
                .map(|ctx| ctx.hub.storage_mut().upsert_radar_rule(&rule))
        };
        match result {
            Some(Ok(())) => {
                self.push_pokeafk_ui_state();
                self.push_pokeafk_toast(
                    if existing_id.is_some() {
                        "Regra do Radar atualizada."
                    } else {
                        "Regra do Radar criada."
                    },
                    "success",
                    None,
                );
            }
            Some(Err(err)) => {
                self.push_pokeafk_toast(&format!("Falha ao salvar regra: {err}"), "error", None);
            }
            None => {}
        }
    }

    fn handle_ui_export_csv(&self, payload: &Value) {
        let filter = EncounterFilter {
            account_id: payload
                .get("account_id")
                .and_then(Value::as_str)
                .and_then(|s| Uuid::parse_str(s).ok()),
            kind: match payload.get("kind").and_then(Value::as_str) {
                Some("capture") => Some(EncounterKind::Capture),
                Some("flee") => Some(EncounterKind::Flee),
                _ => None,
            },
            shiny_only: payload.get("kind").and_then(Value::as_str) == Some("shiny"),
            species_query: payload
                .get("species")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
            limit: 5_000,
        };

        let csv_result = {
            let guard = self.ivars().context.borrow();
            guard.as_ref().map(|ctx| {
                let encounters = ctx.hub.storage().query_pokeafk_encounters(&filter)?;
                let mut names = HashMap::new();
                for group in ctx.hub.sidebar_groups().unwrap_or_default() {
                    for acc in group.accounts {
                        names.insert(acc.id, acc.account_name);
                    }
                }
                Ok::<(usize, String), crate::model::HubError>((
                    encounters.len(),
                    export_encounters_csv(&encounters, &names),
                ))
            })
        };

        match csv_result {
            Some(Ok((count, csv))) => {
                let filename = format!("pokeafk-historico-{}.csv", unix_now());
                match write_export_file(&filename, &csv) {
                    Ok(path) => self.push_pokeafk_toast(
                        &format!("CSV exportado ({count} registros) em {}.", path.display()),
                        "success",
                        Some(&path),
                    ),
                    Err(err) => self.push_pokeafk_toast(&err, "error", None),
                }
            }
            Some(Err(err)) => {
                self.push_pokeafk_toast(&format!("Erro ao exportar CSV: {err}"), "error", None);
            }
            None => {}
        }
    }

    fn handle_ui_export_backup_json(&self) {
        let json_result = {
            let guard = self.ivars().context.borrow();
            guard
                .as_ref()
                .map(|ctx| ctx.hub.storage().export_pokeafk_backup_json())
        };
        match json_result {
            Some(Ok(body)) => {
                let filename = format!("pokeafk-backup-{}.json", unix_now());
                match write_export_file(&filename, &body) {
                    Ok(path) => self.push_pokeafk_toast(
                        &format!("Backup JSON salvo em {}.", path.display()),
                        "success",
                        Some(&path),
                    ),
                    Err(err) => self.push_pokeafk_toast(&err, "error", None),
                }
            }
            Some(Err(err)) => {
                self.push_pokeafk_toast(&format!("Erro ao exportar backup: {err}"), "error", None);
            }
            None => {}
        }
    }

    fn handle_ui_export_diagnostic_json(&self) {
        let body = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            let st = ctx.hub.storage();
            let trainers = st.list_pokeafk_trainer_states().unwrap_or_default();
            let samples = st.list_diagnostic_samples(500).unwrap_or_default();
            serde_json::to_string_pretty(&json!({
                "exported_at": unix_now(),
                "sanitized": true,
                "trainer_states": trainers,
                "diagnostic_samples": samples,
            }))
            .unwrap_or_else(|_| "{}".to_string())
        };
        let filename = format!("pokeafk-diagnostico-{}.json", unix_now());
        match write_export_file(&filename, &body) {
            Ok(path) => self.push_pokeafk_toast(
                &format!("Diagnóstico sanitizado exportado em {}.", path.display()),
                "success",
                Some(&path),
            ),
            Err(err) => self.push_pokeafk_toast(&err, "error", None),
        }
    }

    fn handle_ui_import_backup_json(&self, raw_json: &str) {
        let result = {
            let mut guard = self.ivars().context.borrow_mut();
            guard
                .as_mut()
                .map(|ctx| ctx.hub.storage_mut().import_pokeafk_backup_json(raw_json))
        };
        match result {
            Some(Ok(report)) => {
                if let Some(ctx) = self.ivars().context.borrow().as_ref() {
                    if let Ok(fps) = ctx.hub.storage().list_recent_radar_fingerprints(2_000) {
                        self.ivars()
                            .pokeafk_state
                            .borrow_mut()
                            .recent_radar_fingerprints = fps;
                    }
                }
                self.push_pokeafk_ui_state();
                if let Some(ctrl) = self.ivars().pokeafk_hub.get() {
                    evaluate_in_page_world(
                        &ctrl.webview,
                        "window.pokeAfkHub && window.pokeAfkHub.closeRestoreModal();",
                    );
                }
                self.push_pokeafk_toast(
                    &format!(
                        "Backup restaurado: {} regras, {} encontros, {} snapshots XP, {} treinadores, {} sessões Farm XP, {} bolsas.",
                        report.radar_rules,
                        report.encounters,
                        report.xp_snapshots,
                        report.trainer_states,
                        report.farm_sessions,
                        report.bag_states_imported
                    ),
                    "success",
                    None,
                );
            }
            Some(Err(err)) => {
                self.push_pokeafk_toast(
                    &format!("Falha ao restaurar backup: {err}"),
                    "error",
                    None,
                );
            }
            None => {}
        }
    }

    fn handle_ui_pick_restore_file(&self) {
        let mtm = MainThreadMarker::from(self);
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseFiles(true);
        panel.setCanChooseDirectories(false);
        panel.setAllowsMultipleSelection(false);
        panel.setTitle(Some(&NSString::from_str(
            "Escolher Backup JSON da Central pokeAFK",
        )));
        let response = panel.runModal();
        if response != NSModalResponseOK {
            return;
        }
        let Some(url) = panel.URL() else {
            return;
        };
        let Some(path) = url.path().map(|p| PathBuf::from(p.to_string())) else {
            return;
        };
        match fs::read_to_string(&path) {
            Ok(raw) => self.handle_ui_import_backup_json(&raw),
            Err(err) => self.push_pokeafk_toast(
                &format!("Não foi possível ler o arquivo: {err}"),
                "error",
                None,
            ),
        }
    }
}

fn write_export_file(filename: &str, contents: &str) -> Result<PathBuf, String> {
    let base_dir = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Downloads"))
        .filter(|dir| dir.exists() || fs::create_dir_all(dir).is_ok())
        .unwrap_or_else(std::env::temp_dir);
    let path = base_dir.join(filename);
    fs::write(&path, contents)
        .map_err(|err| format!("Falha ao gravar arquivo {}: {err}", path.display()))?;
    Ok(path)
}

fn parse_pokemon_spec_from_json(val: &Value) -> PokemonSimSpec {
    let species = val
        .get("species")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Blastoise")
        .to_string();
    let level = val
        .get("level")
        .and_then(Value::as_u64)
        .map(|v| v.clamp(1, 1000) as u16)
        .unwrap_or(100);
    let iv_pct = val
        .get("iv_pct")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite());

    let ivs = if let Some(obj) = val.get("ivs").and_then(Value::as_object) {
        let fb = iv_pct
            .map(|p| ((p.clamp(0.0, 100.0) / 100.0) * 31.0).round() as u8)
            .unwrap_or(15);
        let get_iv = |k: &str| -> u8 {
            obj.get(k)
                .and_then(Value::as_u64)
                .map(|v| v.min(31) as u8)
                .unwrap_or(fb)
        };
        IvSet {
            hp: get_iv("hp"),
            atk: get_iv("atk"),
            def: get_iv("def"),
            spa: get_iv("spa"),
            spd: get_iv("spd"),
            spe: get_iv("spe"),
        }
    } else if let Some(pct) = iv_pct {
        IvSet::from_iv_pct(pct)
    } else {
        IvSet::default()
    };

    let nature = val
        .get("nature")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    let moves: Vec<MoveSpec> = val
        .get("moves")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|m| {
                    let name = m
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())?
                        .to_string();
                    // O catálogo manda: poder e recarga que voltam da UI podem ter sido
                    // calculados antes do bundle vivo chegar.
                    if let Some(known) = lookup_move_spec(&name) {
                        return Some(known);
                    }
                    let move_type = m
                        .get("move_type")
                        .and_then(Value::as_str)
                        .and_then(parse_type)
                        .unwrap_or(PokemonType::Normal);
                    let power = m
                        .get("power")
                        .and_then(Value::as_u64)
                        .map_or(0, |v| v.min(250) as u32);
                    let category = match m
                        .get("category")
                        .and_then(Value::as_str)
                        .map(|s| s.to_ascii_lowercase())
                        .as_deref()
                    {
                        Some("physical") => MoveCategory::Physical,
                        Some("special") => MoveCategory::Special,
                        _ => MoveCategory::Special,
                    };
                    let cooldown_secs = m
                        .get("cooldown_secs")
                        .and_then(Value::as_f64)
                        .filter(|&v| v.is_finite() && v > 0.1)
                        .unwrap_or(1.8)
                        .clamp(0.4, 20.0);
                    let is_aoe = m.get("is_aoe").and_then(Value::as_bool).unwrap_or(false);
                    Some(MoveSpec {
                        name,
                        move_type,
                        power,
                        category,
                        cooldown_secs,
                        is_aoe,
                        accuracy: 100,
                        dodge: is_aoe,
                        high_crit: false,
                        multi_hit: 1,
                        learn_level: 1,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let vip_active = val
        .get("vip_active")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let xp_bonus_mult = val
        .get("xp_bonus_mult")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v.clamp(0.1, 100.0))
        .unwrap_or(1.0);
    let target_level = val
        .get("target_level")
        .and_then(Value::as_u64)
        .map(|v| v.clamp(1, 1000) as u16)
        .filter(|&t| t > level);
    let is_shiny = val
        .get("is_shiny")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let label = val
        .get("label")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let trainer_level = val
        .get("trainer_level")
        .and_then(Value::as_u64)
        .map(|v| v.clamp(1, 2000) as u16);
    let exp_share_active = val
        .get("exp_share_active")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let exp_share_party_count = val
        .get("exp_share_party_count")
        .and_then(Value::as_u64)
        .map(|v| v.clamp(1, 6) as u8)
        .unwrap_or(1);

    PokemonSimSpec {
        species,
        level,
        ivs,
        iv_pct,
        nature,
        moves,
        vip_active,
        xp_bonus_mult,
        target_level,
        is_shiny,
        label,
        trainer_level,
        exp_share_active,
        exp_share_party_count,
    }
}

fn parse_hunt_filters_from_json(val: &Value) -> HuntFilters {
    let trainer_level = val
        .get("trainer_level")
        .and_then(Value::as_u64)
        .map(|v| v.clamp(1, 2000) as u16);
    let badges = val
        .get("badges")
        .and_then(Value::as_u64)
        .map(|v| v.min(24) as u8);
    let badges_by_region = val
        .get("badges_by_region")
        .and_then(Value::as_object)
        .map(|obj| {
            let count = |region: &str| {
                obj.get(region)
                    .and_then(Value::as_u64)
                    .map_or(8, |v| v.min(8) as u8)
            };
            BadgesByRegion {
                kanto: count("kanto"),
                johto: count("johto"),
                hoenn: count("hoenn"),
                sinnoh: count("sinnoh"),
            }
        });
    let regions = val
        .get("regions")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let owned_passes = val
        .get("owned_passes")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let include_locked_passes = val
        .get("include_locked_passes")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let max_risk = match val.get("max_risk").and_then(Value::as_str) {
        Some("safe") => Some(RiskLevel::Safe),
        Some("danger") => Some(RiskLevel::Danger),
        Some("high_risk") => Some(RiskLevel::HighRisk),
        _ => None,
    };
    let search = val
        .get("search")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    HuntFilters {
        trainer_level,
        badges,
        badges_by_region,
        regions,
        owned_passes,
        include_locked_passes,
        max_risk,
        search,
    }
}

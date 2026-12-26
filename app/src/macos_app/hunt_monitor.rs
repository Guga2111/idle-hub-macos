//! Janela **Monitor de caçadas**: estado, ganhos e tarefas de cada conta pokeAFK, separada da
//! janela principal para ficar em outra tela.

use std::cell::Cell;

use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSFloatingWindowLevel, NSNormalWindowLevel,
    NSWindow, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_foundation::{
    ns_string, MainThreadMarker, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};
use objc2_web_kit::{
    WKUserContentController, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};
use serde_json::{json, Value};
use uuid::Uuid;

use super::pokeafk_hub::{PokeAfkUiMessageHandler, HUB_CSS};
use super::{evaluate_in_page_world, theme, unix_now, AppDelegate, HubWindow};
use crate::config::WindowState;
use crate::game_modules::pokeafk::models::PokeAfkAlertPrefs;
use crate::game_modules::pokeafk::monitor::{
    account_tasks, HuntState, MonitorReading, MonitorTotals,
};
use crate::game_modules::pokeafk::POKEAFK_UI_HANDLER_NAME;
use crate::game_modules::{module_for_group_key, GameModuleId};
use crate::topidle::VoteStatus;

const MONITOR_HTML: &str = include_str!("../../assets/pokeafk/monitor.html");
const DEFAULT_SIZE: (f64, f64) = (380.0, 620.0);
const MIN_SIZE: (f64, f64) = (300.0, 260.0);
/// Leitura do Analisador que ainda conta como "agora" para ganhos.
const SESSION_FRESH_SECS: i64 = 90;

/// Última leitura de uma conta. Os ganhos sobrevivem ao Analisador fechado, com a hora deles.
#[derive(Default)]
pub(super) struct AccountReading {
    reading: MonitorReading,
    read_at: i64,
    session_at: i64,
}

impl AccountReading {
    pub(super) fn update(&mut self, mut reading: MonitorReading, now: i64) {
        if reading.session.is_some() {
            self.session_at = now;
        } else {
            reading.session = self.reading.session.take();
        }
        self.reading = reading;
        self.read_at = now;
    }
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Weak<AppDelegate>]
    struct MonitorWindowDelegate;

    unsafe impl NSObjectProtocol for MonitorWindowDelegate {}

    unsafe impl NSWindowDelegate for MonitorWindowDelegate {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _sender: &NSWindow) -> bool {
            if let Some(owner) = self.ivars().load() {
                owner.close_hunt_monitor();
            }
            false
        }
    }
);

pub(super) struct HuntMonitorWindow {
    window: Retained<NSWindow>,
    _delegate: Retained<MonitorWindowDelegate>,
    webview: Retained<WKWebView>,
    user_content_controller: Retained<WKUserContentController>,
    web_ready: Cell<bool>,
}

fn account_id(payload: &Value) -> Option<Uuid> {
    Uuid::parse_str(payload.get("account_id")?.as_str()?).ok()
}

impl AppDelegate {
    pub(super) fn is_hunt_monitor_open(&self) -> bool {
        self.ivars().hunt_monitor.borrow().is_some()
    }

    pub(super) fn toggle_hunt_monitor(&self) {
        if self.is_hunt_monitor_open() {
            self.close_hunt_monitor();
        } else if self.activation_allows_games() && self.has_pokeafk_accounts() {
            self.open_hunt_monitor();
        }
    }

    fn open_hunt_monitor(&self) {
        let mtm = MainThreadMarker::from(self);
        let window = HubWindow::create(
            mtm,
            NSRect::new(
                NSPoint::new(160.0, 160.0),
                NSSize::new(DEFAULT_SIZE.0, DEFAULT_SIZE.1),
            ),
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Miniaturizable
                | NSWindowStyleMask::Resizable,
            NSBackingStoreType::Buffered,
            false,
        );
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(ns_string!("Idle Hub — Monitor de caçadas"));
        window.setMinSize(NSSize::new(MIN_SIZE.0, MIN_SIZE.1));
        window.setBackgroundColor(Some(&theme::BACKGROUND.color()));
        // O macOS guarda posição e tamanho, inclusive em outra tela.
        window.setFrameAutosaveName(ns_string!("HuntMonitor"));
        let delegate: Retained<MonitorWindowDelegate> = {
            let this = MonitorWindowDelegate::alloc(mtm).set_ivars(Weak::new(self));
            unsafe { msg_send![super(this), init] }
        };
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

        let ucc = unsafe { WKUserContentController::new(mtm) };
        let handler = PokeAfkUiMessageHandler::new(mtm, self);
        let cfg = unsafe { WKWebViewConfiguration::new(mtm) };
        let Some(root) = window.contentView() else {
            return;
        };
        let webview = unsafe {
            ucc.addScriptMessageHandler_name(
                ProtocolObject::from_ref(&*handler),
                &NSString::from_str(POKEAFK_UI_HANDLER_NAME),
            );
            cfg.setUserContentController(&ucc);
            cfg.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), root.bounds(), &cfg)
        };
        webview.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        root.addSubview(&webview);
        let html = MONITOR_HTML.replace("/*__POKEAFK_HUB_CSS__*/", HUB_CSS);
        unsafe { webview.loadHTMLString_baseURL(&NSString::from_str(&html), None) };

        *self.ivars().hunt_monitor.borrow_mut() = Some(HuntMonitorWindow {
            window: window.clone(),
            _delegate: delegate,
            webview,
            user_content_controller: ucc,
            web_ready: Cell::new(false),
        });
        self.apply_monitor_pin();
        if self.no_activate_for_testing() {
            window.orderFront(None);
        } else {
            window.makeKeyAndOrderFront(None);
        }
        self.sync_monitor_controls();
    }

    /// Fecha a janela e libera a página dela; as leituras continuam guardadas.
    pub(super) fn close_hunt_monitor(&self) {
        let Some(monitor) = self.ivars().hunt_monitor.borrow_mut().take() else {
            return;
        };
        unsafe {
            monitor
                .user_content_controller
                .removeScriptMessageHandlerForName(&NSString::from_str(POKEAFK_UI_HANDLER_NAME));
        }
        monitor.window.setDelegate(None);
        monitor.window.orderOut(None);
        monitor.webview.removeFromSuperview();
        if !self.ivars().is_terminating.get() {
            self.sync_monitor_controls();
        }
    }

    fn sync_monitor_controls(&self) {
        self.sync_view_mode_controls();
        self.sync_top_bar();
    }

    fn monitor_pinned(&self) -> bool {
        let guard = self.ivars().context.borrow();
        guard
            .as_ref()
            .is_some_and(|ctx| ctx.hub.storage().monitor_pinned().unwrap_or(false))
    }

    fn apply_monitor_pin(&self) {
        let level = if self.monitor_pinned() {
            NSFloatingWindowLevel
        } else {
            NSNormalWindowLevel
        };
        if let Some(monitor) = self.ivars().hunt_monitor.borrow().as_ref() {
            monitor.window.setLevel(level);
        }
    }

    pub(super) fn sync_hunt_monitor_theme(&self) {
        let guard = self.ivars().hunt_monitor.borrow();
        if let Some(monitor) = guard.as_ref().filter(|m| m.web_ready.get()) {
            monitor
                .window
                .setBackgroundColor(Some(&theme::BACKGROUND.color()));
            let js = format!("window.huntMonitor.setTheme({});", self.web_theme_json());
            evaluate_in_page_world(&monitor.webview, &js);
        }
    }

    pub(super) fn handle_hunt_monitor_action(&self, action: &str, payload: &Value) {
        match action {
            "monitor_ready" => {
                if let Some(monitor) = self.ivars().hunt_monitor.borrow().as_ref() {
                    monitor.web_ready.set(true);
                }
                self.sync_hunt_monitor_theme();
                self.push_hunt_monitor();
            }
            "monitor_pin" => {
                let pinned = !self.monitor_pinned();
                if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                    let _ = ctx.hub.storage_mut().set_monitor_pinned(pinned);
                }
                self.apply_monitor_pin();
                self.push_hunt_monitor();
            }
            "monitor_focus" => {
                if let Some(id) = account_id(payload) {
                    self.focus_account_from_monitor(id);
                }
            }
            "monitor_vote" => {
                let account = account_id(payload).and_then(|id| {
                    let guard = self.ivars().context.borrow();
                    guard.as_ref()?.hub.find_account(id).ok()?
                });
                if let Some(account) = account {
                    self.focus_account_from_monitor(account.id);
                    self.vote_for_group_or_account(account.group_id, Some(account.id));
                    self.push_hunt_monitor();
                }
            }
            _ => {}
        }
    }

    fn focus_account_from_monitor(&self, id: Uuid) {
        if self.is_account_popped_out(id) {
            let _ = self.pop_out_account(id);
            return;
        }
        if self.is_pokeafk_hub_open() {
            self.close_pokeafk_hub();
        }
        self.apply_window_state(WindowState::Visible);
        let _ = self.select_or_activate_account(id);
        self.push_hunt_monitor();
    }

    pub(super) fn record_monitor_reading(&self, id: Uuid, reading: MonitorReading) {
        self.ivars()
            .monitor_readings
            .borrow_mut()
            .entry(id)
            .or_default()
            .update(reading, unix_now());
        self.push_hunt_monitor();
    }

    pub(super) fn push_hunt_monitor(&self) {
        let guard = self.ivars().hunt_monitor.borrow();
        let Some(monitor) = guard.as_ref().filter(|m| m.web_ready.get()) else {
            return;
        };
        if let Some(state) = self.hunt_monitor_json() {
            evaluate_in_page_world(
                &monitor.webview,
                &format!("window.huntMonitor.setState({state});"),
            );
        }
    }

    fn hunt_monitor_json(&self) -> Option<Value> {
        let now = unix_now();
        let guard = self.ivars().context.borrow();
        let ctx = guard.as_ref()?;
        let storage = ctx.hub.storage();
        let prefs: PokeAfkAlertPrefs = storage
            .load_pokeafk_alert_prefs_json()
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let bags = storage.list_pokeafk_bag_states().unwrap_or_default();
        let readings = self.ivars().monitor_readings.borrow();
        let mut totals = MonitorTotals::default();
        let mut accounts = Vec::new();
        for view in ctx.hub.sidebar_groups().unwrap_or_default() {
            if module_for_group_key(&view.group.group_key) != Some(GameModuleId::PokeAfk) {
                continue;
            }
            let can_vote = self
                .topidle_vote_link_for_group_key(&view.group.group_key, Some(&view.group.name))
                .is_some();
            for account in &view.accounts {
                let entry = readings.get(&account.id);
                let state = HuntState::of(
                    account.is_active,
                    entry.map(|e| (&e.reading, e.read_at)),
                    now,
                );
                let reading = entry.map(|e| &e.reading);
                let session = reading.and_then(|r| r.session.as_ref());
                let session_age = entry.map_or(0, |e| now - e.session_at);
                let fresh = account.is_active && session_age <= SESSION_FRESH_SECS;
                totals.add(state, session.filter(|_| fresh));
                let vote = can_vote.then(|| VoteStatus::at(account.last_voted_at, now));
                let bag = bags.iter().find(|b| b.account_id == account.id);
                accounts.push(json!({
                    "id": account.id,
                    "name": account.account_name,
                    "state": state,
                    "state_label": state.label(),
                    "reading": reading,
                    "session_age_secs": session.filter(|_| !fresh).map(|_| session_age),
                    "vote_label": vote.map(VoteStatus::label),
                    "tasks": account_tasks(state, reading, bag, &prefs, vote),
                }));
            }
        }
        Some(json!({
            "accounts": accounts,
            "totals": totals,
            "pinned": storage.monitor_pinned().unwrap_or(false),
        }))
    }
}

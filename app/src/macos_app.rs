use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::c_void;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSAutoresizingMaskOptions,
    NSBackingStoreType, NSBezelStyle, NSButton, NSColor, NSMenu, NSMenuItem, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength, NSView, NSWindow, NSWindowDelegate,
    NSWindowStyleMask,
};
use objc2_foundation::{
    ns_string, MainThreadMarker, NSActivityOptions, NSError, NSNotification, NSObject,
    NSObjectProtocol, NSPoint, NSProcessInfo, NSRect, NSSize, NSString, NSURLRequest, NSURL,
    NSUUID,
};
use objc2_web_kit::{
    WKInactiveSchedulingPolicy, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};
use serde_json::{json, Value};

use crate::config::{AppConfig, SchedulingPolicy, WindowState};
use crate::control::{ControlCommand, ControlEnvelope, ControlResponse, ControlServer};
use crate::probe_server::ProbeServer;
use crate::profile::{AccountProfile, ProfileStore};
use crate::telemetry::TelemetryStore;

const TOOLBAR_HEIGHT: f64 = 42.0;

#[link(name = "System", kind = "dylib")]
extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
}

thread_local! {
    static ACTIVE_DELEGATE: RefCell<Option<Retained<AppDelegate>>> = const { RefCell::new(None) };
}

extern "C" fn drain_commands_on_main(_ctx: *mut c_void) {
    ACTIVE_DELEGATE.with(|slot| {
        if let Some(delegate) = slot.borrow().as_ref() {
            delegate.drain_control_commands();
        }
    });
}

fn wake_main_thread() {
    unsafe {
        dispatch_async_f(
            std::ptr::addr_of!(_dispatch_main_q),
            std::ptr::null_mut(),
            drain_commands_on_main,
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewLayout {
    Single(usize),
    Grid,
}

impl ViewLayout {
    fn as_json(self) -> Value {
        match self {
            Self::Single(slot) => json!({ "mode": "single", "slot": slot }),
            Self::Grid => json!({ "mode": "grid" }),
        }
    }
}

struct SessionView {
    profile: AccountProfile,
    webview: Retained<WKWebView>,
    url: String,
}

struct RuntimeContext {
    config: AppConfig,
    profiles: Vec<AccountProfile>,
    telemetry: Arc<TelemetryStore>,
    probe_origin: String,
    command_rx: mpsc::Receiver<ControlEnvelope>,
    _probe_server: Option<ProbeServer>,
    _control_server: Option<ControlServer>,
}

struct AppDelegateIvars {
    context: RefCell<Option<RuntimeContext>>,
    window: OnceCell<Retained<NSWindow>>,
    content_container: OnceCell<Retained<NSView>>,
    status_item: OnceCell<Retained<NSStatusItem>>,
    sessions: RefCell<Vec<SessionView>>,
    layout: Cell<ViewLayout>,
    window_state: Cell<WindowState>,
    activity_token: RefCell<Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>>,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = AppDelegateIvars]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn application_did_finish_launching(&self, _notification: &NSNotification) {
            self.setup_runtime();
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn application_should_terminate_after_last_window_closed(
            &self,
            _sender: &NSApplication,
        ) -> bool {
            false
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn application_should_handle_reopen(
            &self,
            _sender: &NSApplication,
            has_visible_windows: bool,
        ) -> bool {
            if !has_visible_windows {
                self.apply_window_state(WindowState::Visible);
            }
            true
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn application_will_terminate(&self, _notification: &NSNotification) {
            self.release_activity_assertion();
            self.ivars().context.borrow_mut().take();
        }
    }

    unsafe impl NSWindowDelegate for AppDelegate {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _sender: &NSWindow) -> bool {
            self.apply_window_state(WindowState::Hidden);
            false
        }

        #[unsafe(method(windowDidMiniaturize:))]
        fn window_did_miniaturize(&self, _notification: &NSNotification) {
            self.ivars().window_state.set(WindowState::Minimized);
        }

        #[unsafe(method(windowDidDeminiaturize:))]
        fn window_did_deminiaturize(&self, _notification: &NSNotification) {
            self.ivars().window_state.set(WindowState::Visible);
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            self.relayout_sessions();
        }
    }

    impl AppDelegate {
        #[unsafe(method(showWindow:))]
        fn action_show_window(&self, _sender: Option<&AnyObject>) {
            self.apply_window_state(WindowState::Visible);
        }

        #[unsafe(method(minimizeWindow:))]
        fn action_minimize_window(&self, _sender: Option<&AnyObject>) {
            self.apply_window_state(WindowState::Minimized);
        }

        #[unsafe(method(hideWindowToBackground:))]
        fn action_hide_window(&self, _sender: Option<&AnyObject>) {
            self.apply_window_state(WindowState::Hidden);
        }

        #[unsafe(method(switchToSession:))]
        fn action_switch_session(&self, sender: Option<&AnyObject>) {
            if let Some(obj) = sender {
                let tag: isize = unsafe { msg_send![obj, tag] };
                if tag >= 0 {
                    self.switch_layout(ViewLayout::Single(tag as usize));
                }
            }
        }

        #[unsafe(method(switchToGrid:))]
        fn action_switch_grid(&self, _sender: Option<&AnyObject>) {
            self.switch_layout(ViewLayout::Grid);
        }

        #[unsafe(method(quitApp:))]
        fn action_quit_app(&self, _sender: Option<&AnyObject>) {
            let mtm = MainThreadMarker::from(self);
            let app = NSApplication::sharedApplication(mtm);
            app.terminate(None);
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker, context: RuntimeContext) -> Retained<Self> {
        let initial_window_state = context.config.initial_window_state;
        let this = Self::alloc(mtm).set_ivars(AppDelegateIvars {
            context: RefCell::new(Some(context)),
            window: OnceCell::new(),
            content_container: OnceCell::new(),
            status_item: OnceCell::new(),
            sessions: RefCell::new(Vec::new()),
            layout: Cell::new(ViewLayout::Single(0)),
            window_state: Cell::new(initial_window_state),
            activity_token: RefCell::new(None),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn setup_runtime(&self) {
        let mtm = MainThreadMarker::from(self);
        let (config, profiles, probe_origin) = {
            let guard = self.ivars().context.borrow();
            let ctx = guard.as_ref().expect("RuntimeContext indisponível");
            (
                ctx.config.clone(),
                ctx.profiles.clone(),
                ctx.probe_origin.clone(),
            )
        };

        if config.prevent_app_nap && !profiles.is_empty() {
            let process_info = NSProcessInfo::processInfo();
            let token = process_info.beginActivityWithOptions_reason(
                NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
                ns_string!(
                    "Idle Hub mantém sessões WebKit ativas em segundo plano enquanto o Mac está acordado"
                ),
            );
            *self.ivars().activity_token.borrow_mut() = Some(token);
        }

        self.setup_main_menu(mtm);
        self.setup_status_item(mtm, profiles.len());
        self.setup_window(mtm, &config, &profiles, &probe_origin);
        self.apply_window_state(config.initial_window_state);

        if let Some(secs) = config.auto_exit_secs {
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(secs));
                unsafe {
                    dispatch_async_f(
                        std::ptr::addr_of!(_dispatch_main_q),
                        std::ptr::null_mut(),
                        quit_on_main,
                    );
                }
            });
        }
    }

    fn setup_main_menu(&self, mtm: MainThreadMarker) {
        let app = NSApplication::sharedApplication(mtm);
        let main_menu = NSMenu::new(mtm);
        let app_menu_item = NSMenuItem::new(mtm);
        let app_menu = NSMenu::new(mtm);

        let quit_item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                ns_string!("Sair do Idle Hub Probe"),
                Some(sel!(quitApp:)),
                ns_string!("q"),
            )
        };
        unsafe {
            quit_item.setTarget(Some(self));
        }
        app_menu.addItem(&quit_item);
        app_menu_item.setSubmenu(Some(&app_menu));
        main_menu.addItem(&app_menu_item);
        app.setMainMenu(Some(&main_menu));
    }

    fn setup_status_item(&self, mtm: MainThreadMarker, session_count: usize) {
        let status_bar = NSStatusBar::systemStatusBar();
        let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = status_item.button(mtm) {
            button.setTitle(ns_string!("IdleHub"));
        }

        let menu = NSMenu::new(mtm);

        let show_item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                ns_string!("Mostrar janela"),
                Some(sel!(showWindow:)),
                ns_string!(""),
            )
        };
        unsafe { show_item.setTarget(Some(self)) };
        menu.addItem(&show_item);

        let min_item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                ns_string!("Minimizar janela"),
                Some(sel!(minimizeWindow:)),
                ns_string!(""),
            )
        };
        unsafe { min_item.setTarget(Some(self)) };
        menu.addItem(&min_item);

        let hide_item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                ns_string!("Fechar janela (manter em segundo plano)"),
                Some(sel!(hideWindowToBackground:)),
                ns_string!(""),
            )
        };
        unsafe { hide_item.setTarget(Some(self)) };
        menu.addItem(&hide_item);

        if session_count > 0 {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            for idx in 0..session_count {
                let title = NSString::from_str(&format!("Sessão {}", idx + 1));
                let item = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &title,
                        Some(sel!(switchToSession:)),
                        ns_string!(""),
                    )
                };
                item.setTag(idx as isize);
                unsafe { item.setTarget(Some(self)) };
                menu.addItem(&item);
            }
            if session_count > 1 {
                let grid_item = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        ns_string!("Grade 2×2"),
                        Some(sel!(switchToGrid:)),
                        ns_string!(""),
                    )
                };
                unsafe { grid_item.setTarget(Some(self)) };
                menu.addItem(&grid_item);
            }
        }

        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let quit_item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                ns_string!("Sair"),
                Some(sel!(quitApp:)),
                ns_string!("q"),
            )
        };
        unsafe { quit_item.setTarget(Some(self)) };
        menu.addItem(&quit_item);

        status_item.setMenu(Some(&menu));
        let _ = self.ivars().status_item.set(status_item);
    }

    fn setup_window(
        &self,
        mtm: MainThreadMarker,
        config: &AppConfig,
        profiles: &[AccountProfile],
        probe_origin: &str,
    ) {
        let initial_rect = NSRect::new(NSPoint::new(140.0, 140.0), NSSize::new(1120.0, 740.0));
        let style_mask = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;

        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                initial_rect,
                style_mask,
                NSBackingStoreType::Buffered,
                false,
            )
        };

        unsafe {
            window.setReleasedWhenClosed(false);
        }
        let title = NSString::from_str(&format!(
            "Idle Hub WebKit Probe — {} sessões (policy={}, appNap={})",
            profiles.len(),
            config.scheduling_policy.as_str(),
            if config.prevent_app_nap && !profiles.is_empty() {
                "off"
            } else {
                "default"
            }
        ));
        window.setTitle(&title);
        window.setDelegate(Some(ProtocolObject::from_ref(self)));

        let root_view = window.contentView().expect("NSWindow sem contentView");
        let root_bounds = root_view.bounds();

        // Barra superior mínima para alternar sessões e testar segundo plano manualmente.
        let toolbar_rect = NSRect::new(
            NSPoint::new(0.0, root_bounds.size.height - TOOLBAR_HEIGHT),
            NSSize::new(root_bounds.size.width, TOOLBAR_HEIGHT),
        );
        let toolbar = NSView::initWithFrame(NSView::alloc(mtm), toolbar_rect);
        toolbar.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin,
        );
        toolbar.setWantsLayer(true);

        let mut x = 10.0;
        for (idx, profile) in profiles.iter().enumerate() {
            let btn = self.make_button(
                mtm,
                &profile.label,
                NSRect::new(NSPoint::new(x, 6.0), NSSize::new(86.0, 28.0)),
                sel!(switchToSession:),
                idx as isize,
            );
            toolbar.addSubview(&btn);
            x += 92.0;
        }

        if profiles.len() > 1 {
            let grid_btn = self.make_button(
                mtm,
                "Grade 2×2",
                NSRect::new(NSPoint::new(x, 6.0), NSSize::new(94.0, 28.0)),
                sel!(switchToGrid:),
                -1,
            );
            toolbar.addSubview(&grid_btn);
            x += 100.0;
        }

        let min_btn = self.make_button(
            mtm,
            "Minimizar",
            NSRect::new(NSPoint::new(x + 12.0, 6.0), NSSize::new(92.0, 28.0)),
            sel!(minimizeWindow:),
            -1,
        );
        toolbar.addSubview(&min_btn);

        let bg_btn = self.make_button(
            mtm,
            "Segundo plano",
            NSRect::new(NSPoint::new(x + 110.0, 6.0), NSSize::new(122.0, 28.0)),
            sel!(hideWindowToBackground:),
            -1,
        );
        toolbar.addSubview(&bg_btn);

        root_view.addSubview(&toolbar);

        // Container para as WKWebViews.
        let container_rect = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(
                root_bounds.size.width,
                (root_bounds.size.height - TOOLBAR_HEIGHT).max(100.0),
            ),
        );
        let container = NSView::initWithFrame(NSView::alloc(mtm), container_rect);
        container.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        container.setWantsLayer(true);
        root_view.addSubview(&container);

        let wk_policy = to_wk_scheduling_policy(config.scheduling_policy);

        let mut sessions = Vec::with_capacity(profiles.len());
        for profile in profiles {
            let ns_uuid = NSUUID::from_bytes(*profile.data_store_uuid.as_bytes());
            let data_store = unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&ns_uuid, mtm) };
            let wk_config = unsafe { WKWebViewConfiguration::new(mtm) };
            unsafe {
                wk_config.setWebsiteDataStore(&data_store);
                let prefs = wk_config.preferences();
                prefs.setInactiveSchedulingPolicy(wk_policy);
            }

            let webview = unsafe {
                WKWebView::initWithFrame_configuration(
                    WKWebView::alloc(mtm),
                    container.bounds(),
                    &wk_config,
                )
            };
            container.addSubview(&webview);

            let url_str = build_session_url(config, profile, probe_origin);
            let ns_url_str = NSString::from_str(&url_str);
            if let Some(ns_url) = NSURL::URLWithString(&ns_url_str) {
                let request = NSURLRequest::requestWithURL(&ns_url);
                let _ = unsafe { webview.loadRequest(&request) };
            }

            sessions.push(SessionView {
                profile: profile.clone(),
                webview,
                url: url_str,
            });
        }

        // Garante fundo discreto quando 0 sessões estão abertas.
        if sessions.is_empty() {
            window.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
        }

        *self.ivars().sessions.borrow_mut() = sessions;
        let _ = self.ivars().content_container.set(container);
        let _ = self.ivars().window.set(window);
        self.relayout_sessions();
    }

    fn make_button(
        &self,
        mtm: MainThreadMarker,
        title: &str,
        frame: NSRect,
        action: objc2::runtime::Sel,
        tag: isize,
    ) -> Retained<NSButton> {
        let btn = NSButton::initWithFrame(NSButton::alloc(mtm), frame);
        let ns_title = NSString::from_str(title);
        btn.setTitle(&ns_title);
        btn.setBezelStyle(NSBezelStyle::Push);
        btn.setTag(tag);
        unsafe {
            btn.setTarget(Some(self));
            btn.setAction(Some(action));
        }
        btn
    }

    fn switch_layout(&self, layout: ViewLayout) {
        let count = self.ivars().sessions.borrow().len();
        let next = match layout {
            ViewLayout::Single(slot) if count > 0 => ViewLayout::Single(slot.min(count - 1)),
            ViewLayout::Single(_) => ViewLayout::Single(0),
            ViewLayout::Grid => ViewLayout::Grid,
        };
        self.ivars().layout.set(next);
        self.relayout_sessions();
    }

    fn relayout_sessions(&self) {
        let Some(container) = self.ivars().content_container.get() else {
            return;
        };
        let bounds = container.bounds();
        let sessions = self.ivars().sessions.borrow();
        let count = sessions.len();
        if count == 0 {
            return;
        }

        let force_hidden = self.ivars().window_state.get() == WindowState::Hidden;

        match self.ivars().layout.get() {
            ViewLayout::Single(active_idx) => {
                let active = active_idx.min(count - 1);
                for (idx, session) in sessions.iter().enumerate() {
                    session.webview.setFrame(bounds);
                    session.webview.setHidden(force_hidden || idx != active);
                }
            }
            ViewLayout::Grid => {
                let cols = if count <= 1 { 1 } else { 2 };
                let rows = count.div_ceil(cols);
                let cell_w = bounds.size.width / cols as f64;
                let cell_h = bounds.size.height / rows as f64;

                for (idx, session) in sessions.iter().enumerate() {
                    let col = idx % cols;
                    let row = idx / cols;
                    let y = bounds.size.height - ((row + 1) as f64 * cell_h);
                    let frame = NSRect::new(
                        NSPoint::new(col as f64 * cell_w, y),
                        NSSize::new(cell_w, cell_h),
                    );
                    session.webview.setFrame(frame);
                    session.webview.setHidden(force_hidden);
                }
            }
        }
    }

    fn apply_window_state(&self, state: WindowState) {
        let mtm = MainThreadMarker::from(self);
        let Some(window) = self.ivars().window.get() else {
            return;
        };

        match state {
            WindowState::Visible => {
                if window.isMiniaturized() {
                    window.deminiaturize(None);
                }
                self.ivars().window_state.set(state);
                self.relayout_sessions();
                window.makeKeyAndOrderFront(None);
                let app = NSApplication::sharedApplication(mtm);
                #[allow(deprecated)]
                app.activateIgnoringOtherApps(true);
            }
            WindowState::Minimized => {
                if !window.isVisible() {
                    window.orderFront(None);
                }
                if !window.isMiniaturized() {
                    window.miniaturize(None);
                }
                self.ivars().window_state.set(state);
            }
            WindowState::Hidden => {
                if window.isMiniaturized() {
                    window.deminiaturize(None);
                }
                // Oculta as WKWebViews antes de remover a janela da tela para encerrar
                // o loop de renderização (rAF/CVDisplayLink a 60Hz) mantendo timers e workers ativos.
                for session in self.ivars().sessions.borrow().iter() {
                    session.webview.setHidden(true);
                }
                window.orderOut(None);
                self.ivars().window_state.set(state);
            }
        }
    }

    fn drain_control_commands(&self) {
        let pending = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            let mut items = Vec::new();
            while let Ok(env) = ctx.command_rx.try_recv() {
                items.push(env);
            }
            items
        };

        for envelope in pending {
            self.handle_control_envelope(envelope);
        }
    }

    fn handle_control_envelope(&self, envelope: ControlEnvelope) {
        match envelope.command {
            ControlCommand::Status => {
                let status = self.build_status_json();
                let _ = envelope.reply_tx.send(ControlResponse::ok(status));
            }
            ControlCommand::Switch { slot } => {
                let count = self.ivars().sessions.borrow().len();
                if slot >= count {
                    let _ = envelope.reply_tx.send(ControlResponse::err(format!(
                        "slot {slot} fora do intervalo (sessões ativas: {count})"
                    )));
                    return;
                }
                self.switch_layout(ViewLayout::Single(slot));
                let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                    "layout": self.ivars().layout.get().as_json()
                })));
            }
            ControlCommand::Grid => {
                self.switch_layout(ViewLayout::Grid);
                let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                    "layout": self.ivars().layout.get().as_json()
                })));
            }
            ControlCommand::Window { state } => match WindowState::parse(&state) {
                Ok(parsed) => {
                    self.apply_window_state(parsed);
                    let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                        "window_state": self.ivars().window_state.get().as_str()
                    })));
                }
                Err(err) => {
                    let _ = envelope.reply_tx.send(ControlResponse::err(err));
                }
            },
            ControlCommand::EvalJs { slot, script } => {
                let webview = {
                    let sessions = self.ivars().sessions.borrow();
                    sessions.get(slot).map(|s| s.webview.clone())
                };
                let Some(webview) = webview else {
                    let _ = envelope
                        .reply_tx
                        .send(ControlResponse::err(format!("slot {slot} não existe")));
                    return;
                };
                let ns_script = NSString::from_str(&script);
                let reply_tx = envelope.reply_tx;
                let handler = RcBlock::new(move |result: *mut AnyObject, error: *mut NSError| {
                    let response = if !error.is_null() {
                        let err_ref = unsafe { &*error };
                        ControlResponse::err(err_ref.localizedDescription().to_string())
                    } else if result.is_null() {
                        ControlResponse::ok(json!({ "result": null }))
                    } else {
                        let obj_ref = unsafe { &*result };
                        let desc: Retained<NSString> = unsafe { msg_send![obj_ref, description] };
                        let text = desc.to_string();
                        let parsed =
                            serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text));
                        ControlResponse::ok(json!({ "result": parsed }))
                    };
                    let _ = reply_tx.send(response);
                });
                unsafe {
                    webview.evaluateJavaScript_completionHandler(&ns_script, Some(&handler));
                }
            }
            ControlCommand::Quit => {
                let _ = envelope
                    .reply_tx
                    .send(ControlResponse::ok(json!({ "quitting": true })));
                let mtm = MainThreadMarker::from(self);
                let app = NSApplication::sharedApplication(mtm);
                app.terminate(None);
            }
        }
    }

    fn build_status_json(&self) -> Value {
        let (config, telemetry_snap, probe_origin) = {
            let guard = self.ivars().context.borrow();
            let ctx = guard.as_ref().expect("RuntimeContext indisponível");
            (
                ctx.config.clone(),
                ctx.telemetry.snapshot(),
                ctx.probe_origin.clone(),
            )
        };
        let sessions_meta: Vec<Value> = self
            .ivars()
            .sessions
            .borrow()
            .iter()
            .map(|s| {
                let web_pid: i32 = unsafe {
                    let responds: bool =
                        msg_send![&s.webview, respondsToSelector: sel!(_webProcessIdentifier)];
                    if responds {
                        msg_send![&s.webview, _webProcessIdentifier]
                    } else {
                        0
                    }
                };
                json!({
                    "slot_index": s.profile.slot_index,
                    "id": s.profile.id,
                    "data_store_uuid": s.profile.data_store_uuid.to_string(),
                    "expected_token": s.profile.expected_token,
                    "url": s.url,
                    "hidden": s.webview.isHidden(),
                    "web_content_pid": web_pid
                })
            })
            .collect();

        let (window_visible, window_miniaturized) = self
            .ivars()
            .window
            .get()
            .map(|w| (w.isVisible(), w.isMiniaturized()))
            .unwrap_or((false, false));

        json!({
            "pid": std::process::id(),
            "sessions_count": sessions_meta.len(),
            "scheduling_policy": config.scheduling_policy.as_str(),
            "prevent_app_nap": config.prevent_app_nap,
            "window_state": self.ivars().window_state.get().as_str(),
            "window_visible": window_visible,
            "window_miniaturized": window_miniaturized,
            "layout": self.ivars().layout.get().as_json(),
            "probe_origin": probe_origin,
            "sessions": sessions_meta,
            "telemetry": telemetry_snap
        })
    }

    fn release_activity_assertion(&self) {
        if let Some(token) = self.ivars().activity_token.borrow_mut().take() {
            let process_info = NSProcessInfo::processInfo();
            unsafe {
                process_info.endActivity(&token);
            }
        }
    }
}

extern "C" fn quit_on_main(_ctx: *mut c_void) {
    if let Some(mtm) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        app.terminate(None);
    }
}

fn to_wk_scheduling_policy(policy: SchedulingPolicy) -> WKInactiveSchedulingPolicy {
    match policy {
        SchedulingPolicy::None => WKInactiveSchedulingPolicy::None,
        SchedulingPolicy::Throttle => WKInactiveSchedulingPolicy::Throttle,
        SchedulingPolicy::Suspend => WKInactiveSchedulingPolicy::Suspend,
    }
}

fn build_session_url(config: &AppConfig, profile: &AccountProfile, probe_origin: &str) -> String {
    if let Some(custom_url) = &config.target_url {
        return custom_url.clone();
    }
    if config.seed_probe_storage {
        format!(
            "{probe_origin}/?slot={}&token={}&seed=1&workload={}",
            profile.id,
            profile.expected_token,
            config.probe_workload.as_str()
        )
    } else {
        format!(
            "{probe_origin}/?slot={}&seed=0&workload={}",
            profile.id,
            config.probe_workload.as_str()
        )
    }
}

pub fn run(config: AppConfig) -> Result<(), String> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| "a interface AppKit deve ser iniciada na thread principal".to_string())?;

    let profile_store = ProfileStore::load_or_create(&config.state_dir)
        .map_err(|err| format!("falha ao carregar perfis persistentes: {err}"))?;
    let active_profiles = profile_store.active_profiles(config.sessions).to_vec();

    let boot_id = uuid::Uuid::new_v4().simple().to_string();
    let telemetry = TelemetryStore::new(boot_id, active_profiles.clone());

    let (probe_server, probe_origin) = if config.target_url.is_none() && config.sessions > 0 {
        let server = ProbeServer::start(config.port, Arc::clone(&telemetry)).map_err(|err| {
            format!(
                "falha ao iniciar servidor local na porta {}: {err}",
                config.port
            )
        })?;
        let origin = server.origin();
        (Some(server), origin)
    } else {
        (None, String::new())
    };

    let (command_tx, command_rx) = mpsc::channel();
    let control_server = if let Some(sock_path) = &config.control_socket {
        let server =
            ControlServer::start(sock_path, command_tx, wake_main_thread).map_err(|err| {
                format!(
                    "falha ao abrir socket de controle {}: {err}",
                    sock_path.display()
                )
            })?;
        Some(server)
    } else {
        None
    };

    let context = RuntimeContext {
        config,
        profiles: active_profiles,
        telemetry,
        probe_origin,
        command_rx,
        _probe_server: probe_server,
        _control_server: control_server,
    };

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);

    let delegate = AppDelegate::new(mtm, context);
    ACTIVE_DELEGATE.with(|slot| {
        *slot.borrow_mut() = Some(delegate.clone());
    });
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();

    ACTIVE_DELEGATE.with(|slot| {
        slot.borrow_mut().take();
    });
    Ok(())
}

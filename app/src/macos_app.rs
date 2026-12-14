use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, ClassType, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSAutoresizingMaskOptions,
    NSBackingStoreType, NSBezelStyle, NSBorderType, NSBox, NSBoxType, NSButton, NSColor,
    NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventModifierFlags, NSEventType,
    NSFont, NSFontWeightMedium, NSFontWeightSemibold, NSLineBreakMode, NSMenu, NSMenuItem,
    NSScrollView, NSStatusBar, NSStatusItem, NSTextAlignment, NSTextField, NSTitlePosition,
    NSVariableStatusItemLength, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask,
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
use uuid::Uuid;

use crate::config::{AppConfig, SchedulingPolicy, WindowState};
use crate::control::{ControlCommand, ControlEnvelope, ControlResponse, ControlServer};
use crate::hub::{HubManager, SelectOutcome};
use crate::layout::{
    compute_grid_tile_rects, compute_webview_visibility, select_grid_account_ids, RectF,
    MAX_GRID_TILES,
};
use crate::model::{AccountProfile, GameGroupView, ViewMode};

const SIDEBAR_WIDTH: f64 = 276.0;
const SIDEBAR_HEADER_HEIGHT: f64 = 96.0;
const NEW_TAB_CARD_WIDTH: f64 = 540.0;
const NEW_TAB_CARD_HEIGHT: f64 = 420.0;
const GRID_PADDING: f64 = 8.0;
const GRID_GAP: f64 = 8.0;
const GRID_TILE_HEADER_HEIGHT: f64 = 28.0;
const GRID_TILE_BORDER_INSET: f64 = 1.0;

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

define_class!(
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    struct FlippedView;

    impl FlippedView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl FlippedView {
    fn new_with_frame(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

struct ActiveWebView {
    instance_id: u64,
    account_id: Uuid,
    data_store_uuid: Uuid,
    url: String,
    data_store: Retained<WKWebsiteDataStore>,
    webview: Retained<WKWebView>,
}

struct GridTileControls {
    container: Retained<NSBox>,
    header_bar: Retained<NSView>,
    select_button: Retained<NSButton>,
    shortcut_label: Retained<NSTextField>,
    focus_button: Retained<NSButton>,
}

struct NewTabControls {
    overlay: Retained<NSView>,
    card: Retained<NSBox>,
    url_field: Retained<NSTextField>,
    game_name_field: Retained<NSTextField>,
    account_name_field: Retained<NSTextField>,
    error_box: Retained<NSBox>,
    error_label: Retained<NSTextField>,
    cancel_button: Retained<NSButton>,
    submit_button: Retained<NSButton>,
}

struct SidebarControls {
    subtitle_label: Retained<NSTextField>,
    add_button: Retained<NSButton>,
    focus_mode_button: Retained<NSButton>,
    grid_mode_button: Retained<NSButton>,
    scroll_view: Retained<NSScrollView>,
}

struct MenuControls {
    focus_view_item: Retained<NSMenuItem>,
    grid_view_item: Retained<NSMenuItem>,
    account_slot_items: Vec<Retained<NSMenuItem>>,
}

struct RuntimeContext {
    config: AppConfig,
    hub: HubManager,
    command_rx: mpsc::Receiver<ControlEnvelope>,
    _control_server: Option<ControlServer>,
}

struct AppDelegateIvars {
    context: RefCell<Option<RuntimeContext>>,
    window: OnceCell<Retained<NSWindow>>,
    sidebar_controls: OnceCell<SidebarControls>,
    main_area: OnceCell<Retained<NSView>>,
    game_container: OnceCell<Retained<NSView>>,
    grid_backdrop: OnceCell<Retained<NSBox>>,
    grid_tiles: OnceCell<Vec<GridTileControls>>,
    new_tab_controls: OnceCell<NewTabControls>,
    menu_controls: OnceCell<MenuControls>,
    status_item: RefCell<Option<Retained<NSStatusItem>>>,
    status_menu_actions: RefCell<Vec<(String, isize)>>,
    status_menu_account_ids: RefCell<Vec<Uuid>>,
    webviews: RefCell<HashMap<Uuid, ActiveWebView>>,
    shutdown_data_stores: RefCell<Vec<Retained<WKWebsiteDataStore>>>,
    next_webview_instance_id: Cell<u64>,
    sidebar_account_ids: RefCell<Vec<Uuid>>,
    sidebar_group_ids: RefCell<Vec<Uuid>>,
    grid_slot_account_ids: RefCell<Vec<Uuid>>,
    showing_new_tab: Cell<bool>,
    view_mode: Cell<ViewMode>,
    window_state: Cell<WindowState>,
    new_tab_error: RefCell<Option<String>>,
    sidebar_notice: RefCell<Option<String>>,
    activity_token: RefCell<Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>>,
    defer_quit_terminate: Cell<bool>,
    is_terminating: Cell<bool>,
    last_shutdown_closed_webviews: Cell<usize>,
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
            self.handle_dock_reopen(has_visible_windows)
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn application_will_terminate(&self, _notification: &NSNotification) {
            self.teardown_all_sessions();
            self.ivars().context.borrow_mut().take();
        }
    }

    unsafe impl NSWindowDelegate for AppDelegate {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _sender: &NSWindow) -> bool {
            self.apply_window_state(WindowState::Hidden);
            false
        }

        #[unsafe(method(windowWillMiniaturize:))]
        fn window_will_miniaturize(&self, _notification: &NSNotification) {
            self.ivars().window_state.set(WindowState::Minimized);
            self.relayout_views();
            self.rebuild_status_menu();
        }

        #[unsafe(method(windowDidMiniaturize:))]
        fn window_did_miniaturize(&self, _notification: &NSNotification) {
            self.ivars().window_state.set(WindowState::Minimized);
            self.relayout_views();
            self.rebuild_status_menu();
        }

        #[unsafe(method(windowDidDeminiaturize:))]
        fn window_did_deminiaturize(&self, _notification: &NSNotification) {
            self.ivars().window_state.set(WindowState::Visible);
            self.relayout_views();
            self.rebuild_status_menu();
            self.focus_active_surface();
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            self.relayout_views();
            self.rebuild_sidebar();
        }
    }

    impl AppDelegate {
        #[unsafe(method(showWindow:))]
        fn action_show_window(&self, _sender: Option<&AnyObject>) {
            self.apply_window_state(WindowState::Visible);
        }

        #[unsafe(method(closeWindowToMenuBar:))]
        fn action_close_window_to_menu_bar(&self, _sender: Option<&AnyObject>) {
            self.close_window_to_menu_bar();
        }

        #[unsafe(method(minimizeWindow:))]
        fn action_minimize_window(&self, _sender: Option<&AnyObject>) {
            self.apply_window_state(WindowState::Minimized);
        }

        #[unsafe(method(openNewTab:))]
        fn action_open_new_tab(&self, _sender: Option<&AnyObject>) {
            if self.ivars().window_state.get() != WindowState::Visible {
                self.apply_window_state(WindowState::Visible);
            }
            self.open_new_tab_panel(None);
        }

        #[unsafe(method(openNewTabForGroup:))]
        fn action_open_new_tab_for_group(&self, sender: Option<&AnyObject>) {
            if let Some(obj) = sender {
                let tag: isize = unsafe { msg_send![obj, tag] };
                if tag >= 0 {
                    let group_id = self
                        .ivars()
                        .sidebar_group_ids
                        .borrow()
                        .get(tag as usize)
                        .copied();
                    self.open_new_tab_panel(group_id);
                }
            }
        }

        #[unsafe(method(submitNewTab:))]
        fn action_submit_new_tab(&self, _sender: Option<&AnyObject>) {
            let _ = self.submit_current_new_tab_form();
        }

        #[unsafe(method(cancelNewTab:))]
        fn action_cancel_new_tab(&self, _sender: Option<&AnyObject>) {
            self.cancel_new_tab_panel();
        }

        #[unsafe(method(setFocusView:))]
        fn action_set_focus_view(&self, _sender: Option<&AnyObject>) {
            let _ = self.set_view_mode(ViewMode::Focus, true);
        }

        #[unsafe(method(setGridView:))]
        fn action_set_grid_view(&self, _sender: Option<&AnyObject>) {
            let _ = self.set_view_mode(ViewMode::Grid, true);
        }

        #[unsafe(method(toggleViewMode:))]
        fn action_toggle_view_mode(&self, _sender: Option<&AnyObject>) {
            let next = self.ivars().view_mode.get().toggle();
            let _ = self.set_view_mode(next, true);
        }

        #[unsafe(method(selectGridTile:))]
        fn action_select_grid_tile(&self, sender: Option<&AnyObject>) {
            if let Some(obj) = sender {
                let tag: isize = unsafe { msg_send![obj, tag] };
                if tag >= 0 {
                    let _ = self.select_grid_tile(tag as usize, false);
                }
            }
        }

        #[unsafe(method(focusGridTile:))]
        fn action_focus_grid_tile(&self, sender: Option<&AnyObject>) {
            if let Some(obj) = sender {
                let tag: isize = unsafe { msg_send![obj, tag] };
                if tag >= 0 {
                    let _ = self.select_grid_tile(tag as usize, true);
                }
            }
        }

        #[unsafe(method(selectAccountShortcut:))]
        fn action_select_account_shortcut(&self, sender: Option<&AnyObject>) {
            if let Some(obj) = sender {
                let tag: isize = unsafe { msg_send![obj, tag] };
                if tag >= 0 {
                    let _ = self.select_account_by_slot(tag as usize);
                }
            }
        }

        #[unsafe(method(selectPreviousAccount:))]
        fn action_select_previous_account(&self, _sender: Option<&AnyObject>) {
            let _ = self.select_adjacent_account(false);
        }

        #[unsafe(method(selectNextAccount:))]
        fn action_select_next_account(&self, _sender: Option<&AnyObject>) {
            let _ = self.select_adjacent_account(true);
        }

        #[unsafe(method(selectAccountFromSidebar:))]
        fn action_select_account_from_sidebar(&self, sender: Option<&AnyObject>) {
            if let Some(obj) = sender {
                let tag: isize = unsafe { msg_send![obj, tag] };
                if tag >= 0 {
                    if let Some(account_id) = self
                        .ivars()
                        .sidebar_account_ids
                        .borrow()
                        .get(tag as usize)
                        .copied()
                    {
                        let _ = self.select_or_activate_account(account_id);
                    }
                }
            }
        }

        #[unsafe(method(selectAccountFromStatusMenu:))]
        fn action_select_account_from_status_menu(&self, sender: Option<&AnyObject>) {
            if let Some(obj) = sender {
                let tag: isize = unsafe { msg_send![obj, tag] };
                if tag >= 0 {
                    if let Some(account_id) = self
                        .ivars()
                        .status_menu_account_ids
                        .borrow()
                        .get(tag as usize)
                        .copied()
                    {
                        let _ = self.select_or_activate_account(account_id);
                        self.apply_window_state(WindowState::Visible);
                    }
                }
            }
        }

        #[unsafe(method(closeSessionFromSidebar:))]
        fn action_close_session_from_sidebar(&self, sender: Option<&AnyObject>) {
            if let Some(obj) = sender {
                let tag: isize = unsafe { msg_send![obj, tag] };
                if tag >= 0 {
                    if let Some(account_id) = self
                        .ivars()
                        .sidebar_account_ids
                        .borrow()
                        .get(tag as usize)
                        .copied()
                    {
                        let _ = self.close_account_session(account_id);
                    }
                }
            }
        }

        #[unsafe(method(closeSelectedSession:))]
        fn action_close_selected_session(&self, _sender: Option<&AnyObject>) {
            if !self.ivars().showing_new_tab.get() {
                if let Some(account_id) = self.current_selected_account_id() {
                    let _ = self.close_account_session(account_id);
                }
            }
        }

        #[unsafe(method(deleteAccountFromSidebar:))]
        fn action_delete_account_from_sidebar(&self, sender: Option<&AnyObject>) {
            if let Some(obj) = sender {
                let tag: isize = unsafe { msg_send![obj, tag] };
                if tag >= 0 {
                    if let Some(account_id) = self
                        .ivars()
                        .sidebar_account_ids
                        .borrow()
                        .get(tag as usize)
                        .copied()
                    {
                        let _ = self.delete_account_profile(account_id);
                    }
                }
            }
        }

        #[unsafe(method(dismissSidebarNotice:))]
        fn action_dismiss_sidebar_notice(&self, _sender: Option<&AnyObject>) {
            *self.ivars().sidebar_notice.borrow_mut() = None;
            self.rebuild_sidebar();
        }

        #[unsafe(method(quitApp:))]
        fn action_quit_app(&self, _sender: Option<&AnyObject>) {
            let defer = self.ivars().defer_quit_terminate.get();
            self.quit_app_cleanly(defer);
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker, context: RuntimeContext) -> Retained<Self> {
        let initial_window_state = context.config.initial_window_state;
        let initial_view_mode = context.hub.view_mode();
        let initial_showing_new_tab = context.hub.selected_account_id().is_none();

        let this = Self::alloc(mtm).set_ivars(AppDelegateIvars {
            context: RefCell::new(Some(context)),
            window: OnceCell::new(),
            sidebar_controls: OnceCell::new(),
            main_area: OnceCell::new(),
            game_container: OnceCell::new(),
            grid_backdrop: OnceCell::new(),
            grid_tiles: OnceCell::new(),
            new_tab_controls: OnceCell::new(),
            menu_controls: OnceCell::new(),
            status_item: RefCell::new(None),
            status_menu_actions: RefCell::new(Vec::new()),
            status_menu_account_ids: RefCell::new(Vec::new()),
            webviews: RefCell::new(HashMap::new()),
            shutdown_data_stores: RefCell::new(Vec::new()),
            next_webview_instance_id: Cell::new(1),
            sidebar_account_ids: RefCell::new(Vec::new()),
            sidebar_group_ids: RefCell::new(Vec::new()),
            grid_slot_account_ids: RefCell::new(Vec::new()),
            showing_new_tab: Cell::new(initial_showing_new_tab),
            view_mode: Cell::new(initial_view_mode),
            window_state: Cell::new(initial_window_state),
            new_tab_error: RefCell::new(None),
            sidebar_notice: RefCell::new(None),
            activity_token: RefCell::new(None),
            defer_quit_terminate: Cell::new(false),
            is_terminating: Cell::new(false),
            last_shutdown_closed_webviews: Cell::new(0),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn setup_runtime(&self) {
        let mtm = MainThreadMarker::from(self);
        let (config, restored_active_accounts, restored_view_mode) = {
            let guard = self.ivars().context.borrow();
            let ctx = guard.as_ref().expect("RuntimeContext indisponível");
            let active = ctx.hub.active_accounts().unwrap_or_default();
            (ctx.config.clone(), active, ctx.hub.view_mode())
        };

        self.ivars().view_mode.set(restored_view_mode);

        self.setup_main_menu(mtm);
        self.setup_status_item(mtm);
        self.setup_window(mtm);

        for account in &restored_active_accounts {
            self.create_webview_for_account(mtm, account, config.scheduling_policy);
        }

        let has_selected = self.current_selected_account_id().is_some();
        self.ivars().showing_new_tab.set(!has_selected);

        self.sync_activity_assertion();
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.relayout_views();
        self.rebuild_status_menu();
        self.update_window_title();
        self.apply_window_state(config.initial_window_state);
        self.focus_active_surface();

        if let Some(secs) = config.auto_exit_secs {
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(secs));
                schedule_terminate_on_main();
            });
        }
    }

    fn setup_main_menu(&self, mtm: MainThreadMarker) {
        let app = NSApplication::sharedApplication(mtm);
        let main_menu = NSMenu::new(mtm);

        // Menu da aplicação (Idle Hub)
        let app_menu_item = NSMenuItem::new(mtm);
        let app_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Idle Hub"));
        let quit_item = self.make_menu_item(
            mtm,
            "Sair do Idle Hub",
            sel!(quitApp:),
            "q",
            NSEventModifierFlags::Command,
            Some(self),
        );
        app_menu.addItem(&quit_item);
        app_menu_item.setSubmenu(Some(&app_menu));
        main_menu.addItem(&app_menu_item);

        // Menu Abas
        let tabs_menu_item = NSMenuItem::new(mtm);
        let tabs_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Abas"));
        let new_tab_item = self.make_menu_item(
            mtm,
            "Nova aba de jogo",
            sel!(openNewTab:),
            "t",
            NSEventModifierFlags::Command,
            Some(self),
        );
        tabs_menu.addItem(&new_tab_item);
        tabs_menu.addItem(&NSMenuItem::separatorItem(mtm));

        let prev_account_item = self.make_menu_item(
            mtm,
            "Conta anterior",
            sel!(selectPreviousAccount:),
            "[",
            NSEventModifierFlags::Command,
            Some(self),
        );
        tabs_menu.addItem(&prev_account_item);

        let next_account_item = self.make_menu_item(
            mtm,
            "Próxima conta",
            sel!(selectNextAccount:),
            "]",
            NSEventModifierFlags::Command,
            Some(self),
        );
        tabs_menu.addItem(&next_account_item);
        tabs_menu.addItem(&NSMenuItem::separatorItem(mtm));

        let mut account_slot_items = Vec::with_capacity(MAX_GRID_TILES);
        for slot in 0..MAX_GRID_TILES {
            let key = (slot + 1).to_string();
            let title = format!("Conta {}", slot + 1);
            let item = self.make_menu_item(
                mtm,
                &title,
                sel!(selectAccountShortcut:),
                &key,
                NSEventModifierFlags::Command,
                Some(self),
            );
            item.setTag(slot as isize);
            tabs_menu.addItem(&item);
            account_slot_items.push(item);
        }

        tabs_menu.addItem(&NSMenuItem::separatorItem(mtm));

        let close_tab_item = self.make_menu_item(
            mtm,
            "Encerrar sessão atual",
            sel!(closeSelectedSession:),
            "W",
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            Some(self),
        );
        tabs_menu.addItem(&close_tab_item);
        tabs_menu_item.setSubmenu(Some(&tabs_menu));
        main_menu.addItem(&tabs_menu_item);

        // Menu Visualizar (Foco / Grade)
        let view_menu_item = NSMenuItem::new(mtm);
        let view_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Visualizar"));

        let toggle_view_item = self.make_menu_item(
            mtm,
            "Alternar foco e grade",
            sel!(toggleViewMode:),
            "g",
            NSEventModifierFlags::Command,
            Some(self),
        );
        view_menu.addItem(&toggle_view_item);
        view_menu.addItem(&NSMenuItem::separatorItem(mtm));

        let focus_view_item = self.make_menu_item(
            mtm,
            "Visão em foco",
            sel!(setFocusView:),
            "1",
            NSEventModifierFlags::Command | NSEventModifierFlags::Option,
            Some(self),
        );
        view_menu.addItem(&focus_view_item);

        let grid_view_item = self.make_menu_item(
            mtm,
            "Visão em grade",
            sel!(setGridView:),
            "2",
            NSEventModifierFlags::Command | NSEventModifierFlags::Option,
            Some(self),
        );
        view_menu.addItem(&grid_view_item);

        view_menu_item.setSubmenu(Some(&view_menu));
        main_menu.addItem(&view_menu_item);

        // Menu Editar (First Responder para ⌘C/⌘V/⌘X/⌘A funcionarem em NSTextField e WKWebView)
        let edit_menu_item = NSMenuItem::new(mtm);
        let edit_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Editar"));
        for (title, action, key, mods) in [
            ("Desfazer", sel!(undo:), "z", NSEventModifierFlags::Command),
            (
                "Refazer",
                sel!(redo:),
                "Z",
                NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            ),
            ("Recortar", sel!(cut:), "x", NSEventModifierFlags::Command),
            ("Copiar", sel!(copy:), "c", NSEventModifierFlags::Command),
            ("Colar", sel!(paste:), "v", NSEventModifierFlags::Command),
            (
                "Selecionar tudo",
                sel!(selectAll:),
                "a",
                NSEventModifierFlags::Command,
            ),
        ] {
            let item = self.make_menu_item(mtm, title, action, key, mods, None);
            edit_menu.addItem(&item);
        }
        edit_menu_item.setSubmenu(Some(&edit_menu));
        main_menu.addItem(&edit_menu_item);

        // Menu Janela (⌘W oculta janela na barra de menus; ⌘M minimiza)
        let window_menu_item = NSMenuItem::new(mtm);
        let window_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Janela"));
        let close_window_item = self.make_menu_item(
            mtm,
            "Fechar janela",
            sel!(closeWindowToMenuBar:),
            "w",
            NSEventModifierFlags::Command,
            Some(self),
        );
        window_menu.addItem(&close_window_item);

        let minimize_window_item = self.make_menu_item(
            mtm,
            "Minimizar",
            sel!(minimizeWindow:),
            "m",
            NSEventModifierFlags::Command,
            Some(self),
        );
        window_menu.addItem(&minimize_window_item);
        window_menu.addItem(&NSMenuItem::separatorItem(mtm));

        let show_window_item = self.make_menu_item(
            mtm,
            "Mostrar janela",
            sel!(showWindow:),
            "",
            NSEventModifierFlags::empty(),
            Some(self),
        );
        window_menu.addItem(&show_window_item);

        window_menu_item.setSubmenu(Some(&window_menu));
        main_menu.addItem(&window_menu_item);

        app.setMainMenu(Some(&main_menu));
        let _ = self.ivars().menu_controls.set(MenuControls {
            focus_view_item,
            grid_view_item,
            account_slot_items,
        });
    }

    fn make_menu_item(
        &self,
        mtm: MainThreadMarker,
        title: &str,
        action: objc2::runtime::Sel,
        key: &str,
        modifiers: NSEventModifierFlags,
        target: Option<&AnyObject>,
    ) -> Retained<NSMenuItem> {
        let ns_title = NSString::from_str(title);
        let ns_key = NSString::from_str(key);
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &ns_title,
                Some(action),
                &ns_key,
            )
        };
        item.setKeyEquivalentModifierMask(modifiers);
        unsafe {
            item.setTarget(target);
        }
        item
    }

    fn setup_status_item(&self, mtm: MainThreadMarker) {
        let status_bar = NSStatusBar::systemStatusBar();
        let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = status_item.button(mtm) {
            button.setTitle(ns_string!("IdleHub"));
            button.setToolTip(Some(ns_string!("Idle Hub — execução na barra de menus")));
        }
        *self.ivars().status_item.borrow_mut() = Some(status_item);
        self.rebuild_status_menu();
    }

    fn rebuild_status_menu(&self) {
        let mtm = MainThreadMarker::from(self);
        let status_item = { self.ivars().status_item.borrow().clone() };
        let Some(status_item) = status_item else {
            return;
        };

        let (groups, selected_id) = {
            let guard = self.ivars().context.borrow();
            match guard.as_ref() {
                Some(ctx) => (
                    ctx.hub.sidebar_groups().unwrap_or_default(),
                    ctx.hub.selected_account_id(),
                ),
                None => (Vec::new(), None),
            }
        };

        let active_count: usize = groups.iter().map(|g| g.active_count).sum();
        let view_mode = self.ivars().view_mode.get();
        let window_state = self.ivars().window_state.get();

        if let Some(button) = status_item.button(mtm) {
            let title = if active_count > 0 {
                format!("IdleHub ({active_count})")
            } else {
                "IdleHub".to_string()
            };
            button.setTitle(&NSString::from_str(&title));
            let state_desc = match window_state {
                WindowState::Visible => "janela visível",
                WindowState::Minimized => "janela minimizada",
                WindowState::Hidden => "em segundo plano",
            };
            let mode_desc = match view_mode {
                ViewMode::Focus => "Foco",
                ViewMode::Grid => "Grade",
            };
            let tip =
                format!("Idle Hub — {active_count} sessões ativas · {mode_desc} · {state_desc}");
            button.setToolTip(Some(&NSString::from_str(&tip)));
        }

        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        let mut actions: Vec<(String, isize)> = Vec::new();
        let mut menu_account_ids: Vec<Uuid> = Vec::new();
        let mut next_idx: isize = 0;

        let mode_label = match view_mode {
            ViewMode::Focus => "Foco",
            ViewMode::Grid => "Grade",
        };
        let window_label = match window_state {
            WindowState::Visible => "Janela visível",
            WindowState::Minimized => "Minimizado",
            WindowState::Hidden => "Em segundo plano",
        };
        let summary_text = match active_count {
            0 => format!("Nenhuma sessão ativa · {window_label}"),
            1 => format!("1 sessão ativa · {mode_label} · {window_label}"),
            n => format!("{n} sessões ativas · {mode_label} · {window_label}"),
        };
        let summary_item = self.make_menu_item(
            mtm,
            &summary_text,
            sel!(showWindow:),
            "",
            NSEventModifierFlags::empty(),
            None,
        );
        summary_item.setEnabled(false);
        menu.addItem(&summary_item);
        next_idx += 1;

        menu.addItem(&NSMenuItem::separatorItem(mtm));
        next_idx += 1;

        // Mostrar / reabrir janela
        let show_title = match window_state {
            WindowState::Visible => "Trazer janela para frente",
            WindowState::Minimized => "Restaurar janela",
            WindowState::Hidden => "Reabrir janela",
        };
        let show_item = self.make_menu_item(
            mtm,
            show_title,
            sel!(showWindow:),
            "",
            NSEventModifierFlags::empty(),
            Some(self),
        );
        menu.addItem(&show_item);
        actions.push(("show_window".to_string(), next_idx));
        next_idx += 1;

        if window_state == WindowState::Visible {
            let hide_item = self.make_menu_item(
                mtm,
                "Ocultar janela na barra de menus",
                sel!(closeWindowToMenuBar:),
                "",
                NSEventModifierFlags::empty(),
                Some(self),
            );
            menu.addItem(&hide_item);
            actions.push(("hide_window".to_string(), next_idx));
            next_idx += 1;
        }

        menu.addItem(&NSMenuItem::separatorItem(mtm));
        next_idx += 1;

        // Alternância Foco / Grade no menu da barra de menus
        let focus_item = self.make_menu_item(
            mtm,
            "Visão em foco",
            sel!(setFocusView:),
            "",
            NSEventModifierFlags::empty(),
            Some(self),
        );
        focus_item.setState(if view_mode == ViewMode::Focus {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        menu.addItem(&focus_item);
        actions.push(("set_focus".to_string(), next_idx));
        next_idx += 1;

        let grid_item = self.make_menu_item(
            mtm,
            "Visão em grade",
            sel!(setGridView:),
            "",
            NSEventModifierFlags::empty(),
            Some(self),
        );
        grid_item.setState(if view_mode == ViewMode::Grid {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        menu.addItem(&grid_item);
        actions.push(("set_grid".to_string(), next_idx));
        next_idx += 1;

        let toggle_item = self.make_menu_item(
            mtm,
            "Alternar foco e grade",
            sel!(toggleViewMode:),
            "",
            NSEventModifierFlags::empty(),
            Some(self),
        );
        menu.addItem(&toggle_item);
        actions.push(("toggle_view_mode".to_string(), next_idx));
        next_idx += 1;

        let new_tab_item = self.make_menu_item(
            mtm,
            "Nova aba de jogo",
            sel!(openNewTab:),
            "",
            NSEventModifierFlags::empty(),
            Some(self),
        );
        menu.addItem(&new_tab_item);
        actions.push(("new_tab".to_string(), next_idx));
        next_idx += 1;

        // Lista rápida das sessões ativas
        let active_entries: Vec<(&str, &AccountProfile)> = groups
            .iter()
            .flat_map(|g| {
                g.accounts
                    .iter()
                    .filter(|acc| acc.is_active)
                    .map(move |acc| (g.group.name.as_str(), acc))
            })
            .collect();

        if !active_entries.is_empty() {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            next_idx += 1;

            for (group_name, acc) in active_entries {
                let tag = menu_account_ids.len() as isize;
                menu_account_ids.push(acc.id);
                let title = format!("● {group_name} · {}", acc.account_name);
                let item = self.make_menu_item(
                    mtm,
                    &title,
                    sel!(selectAccountFromStatusMenu:),
                    "",
                    NSEventModifierFlags::empty(),
                    Some(self),
                );
                item.setTag(tag);
                if selected_id == Some(acc.id) {
                    item.setState(NSControlStateValueOn);
                }
                menu.addItem(&item);
                actions.push((format!("select_account:{}", acc.id), next_idx));
                next_idx += 1;
            }
        }

        menu.addItem(&NSMenuItem::separatorItem(mtm));
        next_idx += 1;

        let quit_item = self.make_menu_item(
            mtm,
            "Sair do Idle Hub",
            sel!(quitApp:),
            "q",
            NSEventModifierFlags::Command,
            Some(self),
        );
        menu.addItem(&quit_item);
        actions.push(("quit".to_string(), next_idx));

        status_item.setMenu(Some(&menu));
        *self.ivars().status_menu_actions.borrow_mut() = actions;
        *self.ivars().status_menu_account_ids.borrow_mut() = menu_account_ids;
    }

    fn setup_window(&self, mtm: MainThreadMarker) {
        let initial_rect = NSRect::new(NSPoint::new(120.0, 120.0), NSSize::new(1240.0, 780.0));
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
        window.setMinSize(NSSize::new(860.0, 540.0));
        window.setTitle(ns_string!("Idle Hub"));
        window.setDelegate(Some(ProtocolObject::from_ref(self)));

        let root_view = window.contentView().expect("NSWindow sem contentView");
        let root_bounds = root_view.bounds();

        // Sidebar esquerda
        let sidebar_box = make_custom_box(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(SIDEBAR_WIDTH, root_bounds.size.height),
            ),
            &NSColor::windowBackgroundColor(),
            0.0,
        );
        sidebar_box.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);

        // Cabeçalho da sidebar com título, botão + e seletor Foco / Grade
        let header_rect = NSRect::new(
            NSPoint::new(0.0, root_bounds.size.height - SIDEBAR_HEADER_HEIGHT),
            NSSize::new(SIDEBAR_WIDTH, SIDEBAR_HEADER_HEIGHT),
        );
        let header = NSView::initWithFrame(NSView::alloc(mtm), header_rect);
        header.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin,
        );

        let title_label = make_label(
            mtm,
            "Idle Hub",
            NSRect::new(NSPoint::new(16.0, 66.0), NSSize::new(180.0, 22.0)),
            &NSFont::boldSystemFontOfSize(15.0),
            &NSColor::labelColor(),
        );
        header.addSubview(&title_label);

        let subtitle_label = make_label(
            mtm,
            "0 sessões ativas",
            NSRect::new(NSPoint::new(16.0, 48.0), NSSize::new(190.0, 16.0)),
            &NSFont::systemFontOfSize(11.0),
            &NSColor::secondaryLabelColor(),
        );
        header.addSubview(&subtitle_label);

        let add_button = self.make_button(
            mtm,
            "+",
            NSRect::new(
                NSPoint::new(SIDEBAR_WIDTH - 46.0, 54.0),
                NSSize::new(32.0, 28.0),
            ),
            sel!(openNewTab:),
            -1,
        );
        add_button.setFont(Some(&NSFont::boldSystemFontOfSize(16.0)));
        add_button.setToolTip(Some(ns_string!("Nova aba de jogo (⌘T)")));
        header.addSubview(&add_button);

        // Alternador Foco / Grade na sidebar
        let toggle_track = make_custom_box(
            mtm,
            NSRect::new(
                NSPoint::new(14.0, 11.0),
                NSSize::new(SIDEBAR_WIDTH - 28.0, 28.0),
            ),
            &NSColor::controlBackgroundColor(),
            7.0,
        );
        toggle_track.setBorderWidth(1.0);
        toggle_track.setBorderColor(&NSColor::separatorColor());

        let half_w = ((SIDEBAR_WIDTH - 28.0) - 6.0) / 2.0;
        let focus_mode_button = self.make_button(
            mtm,
            "Foco",
            NSRect::new(NSPoint::new(2.0, 2.0), NSSize::new(half_w, 24.0)),
            sel!(setFocusView:),
            -1,
        );
        focus_mode_button.setToolTip(Some(ns_string!("Visão em foco — 1 conta (⌘G)")));
        toggle_track.addSubview(&focus_mode_button);

        let grid_mode_button = self.make_button(
            mtm,
            "Grade",
            NSRect::new(NSPoint::new(4.0 + half_w, 2.0), NSSize::new(half_w, 24.0)),
            sel!(setGridView:),
            -1,
        );
        grid_mode_button.setToolTip(Some(ns_string!("Visão em grade — lado a lado (⌘G)")));
        toggle_track.addSubview(&grid_mode_button);

        header.addSubview(&toggle_track);

        let header_sep = NSBox::initWithFrame(
            NSBox::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(SIDEBAR_WIDTH, 1.0)),
        );
        header_sep.setBoxType(NSBoxType::Separator);
        header_sep.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        header.addSubview(&header_sep);
        sidebar_box.addSubview(&header);

        // Lista rolável da sidebar (grupos de jogos e contas)
        let scroll_rect = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(
                SIDEBAR_WIDTH,
                (root_bounds.size.height - SIDEBAR_HEADER_HEIGHT).max(100.0),
            ),
        );
        let scroll_view = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), scroll_rect);
        scroll_view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        scroll_view.setBorderType(NSBorderType::NoBorder);
        scroll_view.setHasVerticalScroller(true);
        scroll_view.setDrawsBackground(false);
        sidebar_box.addSubview(&scroll_view);

        root_view.addSubview(&sidebar_box);

        // Divisor vertical entre sidebar e área principal
        let divider = NSBox::initWithFrame(
            NSBox::alloc(mtm),
            NSRect::new(
                NSPoint::new(SIDEBAR_WIDTH, 0.0),
                NSSize::new(1.0, root_bounds.size.height),
            ),
        );
        divider.setBoxType(NSBoxType::Separator);
        divider.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
        root_view.addSubview(&divider);

        // Área principal (Foco 100% jogo, Grade lado a lado OU painel Nova Aba)
        let main_rect = NSRect::new(
            NSPoint::new(SIDEBAR_WIDTH + 1.0, 0.0),
            NSSize::new(
                (root_bounds.size.width - SIDEBAR_WIDTH - 1.0).max(200.0),
                root_bounds.size.height,
            ),
        );
        let main_area = NSView::initWithFrame(NSView::alloc(mtm), main_rect);
        main_area.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        root_view.addSubview(&main_area);

        // Container para WKWebViews (em Foco 100% tela; em Grade, backdrop + 4 molduras atrás das WebViews)
        let game_container = NSView::initWithFrame(NSView::alloc(mtm), main_area.bounds());
        game_container.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        game_container.setWantsLayer(true);

        let grid_backdrop = make_custom_box(
            mtm,
            game_container.bounds(),
            &NSColor::underPageBackgroundColor(),
            0.0,
        );
        grid_backdrop.setHidden(true);
        game_container.addSubview(&grid_backdrop);

        let mut grid_tiles = Vec::with_capacity(MAX_GRID_TILES);
        for slot in 0..MAX_GRID_TILES {
            let tile = self.build_grid_tile_controls(mtm, slot);
            game_container.addSubview(&tile.container);
            grid_tiles.push(tile);
        }

        main_area.addSubview(&game_container);

        // Painel nativo de Nova Aba (+)
        let new_tab_controls = self.build_new_tab_panel(mtm, main_area.bounds());
        main_area.addSubview(&new_tab_controls.overlay);

        // Cadeia inicial de keyView para navegação por teclado
        unsafe {
            add_button.setNextKeyView(Some(&focus_mode_button));
            focus_mode_button.setNextKeyView(Some(&grid_mode_button));
            grid_mode_button.setNextKeyView(Some(&add_button));
        }
        window.setInitialFirstResponder(Some(&new_tab_controls.url_field));

        let _ = self.ivars().sidebar_controls.set(SidebarControls {
            subtitle_label,
            add_button,
            focus_mode_button,
            grid_mode_button,
            scroll_view,
        });
        let _ = self.ivars().main_area.set(main_area);
        let _ = self.ivars().game_container.set(game_container);
        let _ = self.ivars().grid_backdrop.set(grid_backdrop);
        let _ = self.ivars().grid_tiles.set(grid_tiles);
        let _ = self.ivars().new_tab_controls.set(new_tab_controls);
        let _ = self.ivars().window.set(window);
    }

    fn build_grid_tile_controls(
        &self,
        mtm: MainThreadMarker,
        slot_index: usize,
    ) -> GridTileControls {
        let initial_frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(300.0, 240.0));
        let container =
            make_custom_box(mtm, initial_frame, &NSColor::controlBackgroundColor(), 8.0);
        container.setBorderWidth(1.0);
        container.setBorderColor(&NSColor::separatorColor());
        container.setHidden(true);

        let header_bar = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(
                NSPoint::new(0.0, initial_frame.size.height - GRID_TILE_HEADER_HEIGHT),
                NSSize::new(initial_frame.size.width, GRID_TILE_HEADER_HEIGHT),
            ),
        );

        let select_button = self.make_button(
            mtm,
            "",
            NSRect::new(NSPoint::new(8.0, 3.0), NSSize::new(180.0, 22.0)),
            sel!(selectGridTile:),
            slot_index as isize,
        );
        select_button.setBordered(false);
        select_button.setAlignment(NSTextAlignment::Left);
        select_button.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        let title_font = unsafe { NSFont::systemFontOfSize_weight(11.5, NSFontWeightMedium) };
        select_button.setFont(Some(&title_font));
        select_button.setToolTip(Some(ns_string!("Selecionar esta conta na grade")));
        header_bar.addSubview(&select_button);

        let shortcut_text = format!("⌘{}", slot_index + 1);
        let shortcut_label = make_label(
            mtm,
            &shortcut_text,
            NSRect::new(NSPoint::new(190.0, 5.0), NSSize::new(28.0, 18.0)),
            &NSFont::systemFontOfSize(10.5),
            &NSColor::secondaryLabelColor(),
        );
        shortcut_label.setAlignment(NSTextAlignment::Right);
        header_bar.addSubview(&shortcut_label);

        let focus_button = self.make_button(
            mtm,
            "Focar",
            NSRect::new(NSPoint::new(224.0, 3.0), NSSize::new(66.0, 22.0)),
            sel!(focusGridTile:),
            slot_index as isize,
        );
        focus_button.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        focus_button.setToolTip(Some(ns_string!("Abrir esta conta em visão de foco")));
        header_bar.addSubview(&focus_button);

        container.addSubview(&header_bar);

        GridTileControls {
            container,
            header_bar,
            select_button,
            shortcut_label,
            focus_button,
        }
    }

    fn build_new_tab_panel(&self, mtm: MainThreadMarker, bounds: NSRect) -> NewTabControls {
        let overlay = NSView::initWithFrame(NSView::alloc(mtm), bounds);
        overlay.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );

        let card_x = ((bounds.size.width - NEW_TAB_CARD_WIDTH) * 0.5).max(24.0);
        let card_y = ((bounds.size.height - NEW_TAB_CARD_HEIGHT) * 0.5).max(24.0);
        let card = make_custom_box(
            mtm,
            NSRect::new(
                NSPoint::new(card_x, card_y),
                NSSize::new(NEW_TAB_CARD_WIDTH, NEW_TAB_CARD_HEIGHT),
            ),
            &NSColor::controlBackgroundColor(),
            12.0,
        );
        card.setBorderWidth(1.0);
        card.setBorderColor(&NSColor::separatorColor());

        let content_w = NEW_TAB_CARD_WIDTH - 48.0;

        let heading = make_label(
            mtm,
            "Abrir nova aba de jogo",
            NSRect::new(NSPoint::new(24.0, 366.0), NSSize::new(content_w, 26.0)),
            &NSFont::boldSystemFontOfSize(19.0),
            &NSColor::labelColor(),
        );
        card.addSubview(&heading);

        let subtitle = make_wrapping_label(
            mtm,
            "Informe a URL HTTPS do jogo. Cada aba roda em um perfil isolado e cada jogo permite até 4 sessões simultâneas.",
            NSRect::new(NSPoint::new(24.0, 324.0), NSSize::new(content_w, 36.0)),
            &NSFont::systemFontOfSize(12.5),
            &NSColor::secondaryLabelColor(),
        );
        card.addSubview(&subtitle);

        let medium_label_font =
            unsafe { NSFont::systemFontOfSize_weight(12.5, NSFontWeightMedium) };

        let url_label = make_label(
            mtm,
            "URL HTTPS do jogo",
            NSRect::new(NSPoint::new(24.0, 294.0), NSSize::new(content_w, 18.0)),
            &medium_label_font,
            &NSColor::labelColor(),
        );
        card.addSubview(&url_label);

        let url_field = make_input_field(
            mtm,
            "https://pmotschmann.github.io/Evolve/",
            NSRect::new(NSPoint::new(24.0, 262.0), NSSize::new(content_w, 28.0)),
        );
        card.addSubview(&url_field);

        let game_label = make_label(
            mtm,
            "Nome do jogo (opcional)",
            NSRect::new(NSPoint::new(24.0, 232.0), NSSize::new(content_w, 18.0)),
            &medium_label_font,
            &NSColor::labelColor(),
        );
        card.addSubview(&game_label);

        let game_name_field = make_input_field(
            mtm,
            "Ex.: Evolve Idle (se vazio, usa o domínio)",
            NSRect::new(NSPoint::new(24.0, 200.0), NSSize::new(content_w, 28.0)),
        );
        card.addSubview(&game_name_field);

        let account_label = make_label(
            mtm,
            "Nome ou identificação da conta (opcional)",
            NSRect::new(NSPoint::new(24.0, 170.0), NSSize::new(content_w, 18.0)),
            &medium_label_font,
            &NSColor::labelColor(),
        );
        card.addSubview(&account_label);

        let account_name_field = make_input_field(
            mtm,
            "Ex.: Principal, Farm 2 (se vazio, gera Conta 1, Conta 2...)",
            NSRect::new(NSPoint::new(24.0, 138.0), NSSize::new(content_w, 28.0)),
        );
        card.addSubview(&account_name_field);

        // Banner inline de erro/orientação (URL não-HTTPS ou limite 4/4 atingido)
        let error_box = make_custom_box(
            mtm,
            NSRect::new(NSPoint::new(24.0, 66.0), NSSize::new(content_w, 58.0)),
            &NSColor::systemRedColor().colorWithAlphaComponent(0.12),
            8.0,
        );
        error_box.setBorderWidth(1.0);
        error_box.setBorderColor(&NSColor::systemRedColor().colorWithAlphaComponent(0.45));
        error_box.setHidden(true);

        let error_label = make_wrapping_label(
            mtm,
            "",
            NSRect::new(NSPoint::new(12.0, 8.0), NSSize::new(content_w - 24.0, 42.0)),
            &NSFont::systemFontOfSize(12.0),
            &NSColor::systemRedColor(),
        );
        error_box.addSubview(&error_label);
        card.addSubview(&error_box);

        let submit_button = self.make_button(
            mtm,
            "Abrir jogo",
            NSRect::new(
                NSPoint::new(NEW_TAB_CARD_WIDTH - 134.0, 20.0),
                NSSize::new(110.0, 32.0),
            ),
            sel!(submitNewTab:),
            -1,
        );
        submit_button.setKeyEquivalent(ns_string!("\r"));
        card.addSubview(&submit_button);

        let cancel_button = self.make_button(
            mtm,
            "Cancelar",
            NSRect::new(
                NSPoint::new(NEW_TAB_CARD_WIDTH - 240.0, 20.0),
                NSSize::new(96.0, 32.0),
            ),
            sel!(cancelNewTab:),
            -1,
        );
        cancel_button.setKeyEquivalent(ns_string!("\u{1b}"));
        card.addSubview(&cancel_button);

        // Anel completo de keyView para Tab / Shift-Tab no formulário Nova Aba
        unsafe {
            url_field.setNextKeyView(Some(&game_name_field));
            game_name_field.setNextKeyView(Some(&account_name_field));
            account_name_field.setNextKeyView(Some(&cancel_button));
            cancel_button.setNextKeyView(Some(&submit_button));
            submit_button.setNextKeyView(Some(&url_field));
        }

        overlay.addSubview(&card);

        NewTabControls {
            overlay,
            card,
            url_field,
            game_name_field,
            account_name_field,
            error_box,
            error_label,
            cancel_button,
            submit_button,
        }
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

    fn create_webview_for_account(
        &self,
        mtm: MainThreadMarker,
        account: &AccountProfile,
        policy: SchedulingPolicy,
    ) {
        if self.ivars().webviews.borrow().contains_key(&account.id) {
            return;
        }
        let Some(container) = self.ivars().game_container.get() else {
            return;
        };

        let ns_uuid = NSUUID::from_bytes(*account.data_store_uuid.as_bytes());
        let data_store = unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&ns_uuid, mtm) };
        let wk_config = unsafe { WKWebViewConfiguration::new(mtm) };
        unsafe {
            wk_config.setWebsiteDataStore(&data_store);
            let prefs = wk_config.preferences();
            prefs.setInactiveSchedulingPolicy(to_wk_scheduling_policy(policy));
        }

        let webview = unsafe {
            WKWebView::initWithFrame_configuration(
                WKWebView::alloc(mtm),
                container.bounds(),
                &wk_config,
            )
        };
        webview.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
        webview.setHidden(true);
        container.addSubview(&webview);

        let ns_url_str = NSString::from_str(&account.url);
        if let Some(ns_url) = NSURL::URLWithString(&ns_url_str) {
            let request = NSURLRequest::requestWithURL(&ns_url);
            let _ = unsafe { webview.loadRequest(&request) };
        }

        let instance_id = self.ivars().next_webview_instance_id.get();
        self.ivars().next_webview_instance_id.set(instance_id + 1);

        self.ivars().webviews.borrow_mut().insert(
            account.id,
            ActiveWebView {
                instance_id,
                account_id: account.id,
                data_store_uuid: account.data_store_uuid,
                url: account.url.clone(),
                data_store,
                webview,
            },
        );
    }

    fn destroy_webview(&self, account_id: Uuid) {
        if let Some(active) = self.ivars().webviews.borrow_mut().remove(&account_id) {
            unsafe {
                active.webview.stopLoading();
            }
            active.webview.setHidden(true);
            active.webview.removeFromSuperview();
        }
    }

    fn teardown_all_sessions(&self) -> usize {
        if self.ivars().is_terminating.replace(true) {
            return self.ivars().last_shutdown_closed_webviews.get();
        }

        let drained: Vec<ActiveWebView> = self
            .ivars()
            .webviews
            .borrow_mut()
            .drain()
            .map(|(_, entry)| entry)
            .collect();
        let closed_count = drained.len();
        let mut stores = self.ivars().shutdown_data_stores.borrow_mut();
        for active in drained {
            // Mantém o WKWebsiteDataStore vivo até NSApplicationWillTerminateNotification
            // para que o WebKit.Networking conclua o flush de cookies em disco antes do exit(0).
            stores.push(active.data_store);
            unsafe {
                active.webview.stopLoading();
            }
            active.webview.setHidden(true);
            active.webview.removeFromSuperview();
        }
        drop(stores);

        self.release_activity_assertion();

        if let Some(status_item) = self.ivars().status_item.borrow_mut().take() {
            let status_bar = NSStatusBar::systemStatusBar();
            status_bar.removeStatusItem(&status_item);
        }

        self.ivars().last_shutdown_closed_webviews.set(closed_count);
        closed_count
    }

    fn quit_app_cleanly(&self, defer_terminate: bool) -> usize {
        let closed_count = self.teardown_all_sessions();
        if defer_terminate {
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(60));
                schedule_terminate_on_main();
            });
        } else {
            let mtm = MainThreadMarker::from(self);
            let app = NSApplication::sharedApplication(mtm);
            app.terminate(None);
        }
        closed_count
    }

    fn set_view_mode(
        &self,
        mode: ViewMode,
        leave_new_tab_if_sessions_exist: bool,
    ) -> Result<ViewMode, String> {
        let updated = {
            let mut guard = self.ivars().context.borrow_mut();
            let Some(ctx) = guard.as_mut() else {
                return Err("RuntimeContext indisponível".into());
            };
            ctx.hub.set_view_mode(mode).map_err(|err| err.to_string())?
        };

        self.ivars().view_mode.set(updated);
        if leave_new_tab_if_sessions_exist && !self.ivars().webviews.borrow().is_empty() {
            self.set_new_tab_error(None);
            self.ivars().showing_new_tab.set(false);
        }

        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.relayout_views();
        self.rebuild_status_menu();
        self.update_window_title();
        self.focus_active_surface();
        Ok(updated)
    }

    fn select_grid_tile(
        &self,
        slot_index: usize,
        switch_to_focus: bool,
    ) -> Result<AccountProfile, String> {
        let account_id = self
            .ivars()
            .grid_slot_account_ids
            .borrow()
            .get(slot_index)
            .copied()
            .ok_or_else(|| format!("posição {slot_index} da grade não possui conta ativa"))?;

        let account = self.select_or_activate_account(account_id)?;
        if switch_to_focus {
            self.set_view_mode(ViewMode::Focus, true)?;
        }
        Ok(account)
    }

    fn select_account_by_slot(&self, slot_index: usize) -> Result<Option<AccountProfile>, String> {
        let mtm = MainThreadMarker::from(self);
        let (selected, policy) = {
            let mut guard = self.ivars().context.borrow_mut();
            let Some(ctx) = guard.as_mut() else {
                return Ok(None);
            };
            (
                ctx.hub
                    .select_account_by_slot(slot_index)
                    .map_err(|err| err.to_string())?,
                ctx.config.scheduling_policy,
            )
        };

        if let Some(account) = selected {
            *self.ivars().sidebar_notice.borrow_mut() = None;
            self.set_new_tab_error(None);
            self.create_webview_for_account(mtm, &account, policy);
            self.ivars().showing_new_tab.set(false);
            self.sync_activity_assertion();
            self.sync_view_mode_controls();
            self.rebuild_sidebar();
            self.relayout_views();
            self.rebuild_status_menu();
            self.update_window_title();
            self.focus_active_surface();
            Ok(Some(account))
        } else {
            Ok(None)
        }
    }

    fn select_adjacent_account(&self, forward: bool) -> Result<Option<AccountProfile>, String> {
        let mtm = MainThreadMarker::from(self);
        let (selected, policy) = {
            let mut guard = self.ivars().context.borrow_mut();
            let Some(ctx) = guard.as_mut() else {
                return Ok(None);
            };
            (
                ctx.hub
                    .select_adjacent_account(forward)
                    .map_err(|err| err.to_string())?,
                ctx.config.scheduling_policy,
            )
        };

        if let Some(account) = selected {
            *self.ivars().sidebar_notice.borrow_mut() = None;
            self.set_new_tab_error(None);
            self.create_webview_for_account(mtm, &account, policy);
            self.ivars().showing_new_tab.set(false);
            self.sync_activity_assertion();
            self.sync_view_mode_controls();
            self.rebuild_sidebar();
            self.relayout_views();
            self.rebuild_status_menu();
            self.update_window_title();
            self.focus_active_surface();
            Ok(Some(account))
        } else {
            Ok(None)
        }
    }

    fn open_new_tab_panel(&self, prefill_group_id: Option<Uuid>) {
        let prefill = prefill_group_id.and_then(|gid| {
            let guard = self.ivars().context.borrow();
            guard
                .as_ref()
                .and_then(|ctx| ctx.hub.group_prefill(gid).ok().flatten())
        });

        if let Some(controls) = self.ivars().new_tab_controls.get() {
            if let Some((group, url)) = prefill {
                controls.url_field.setStringValue(&NSString::from_str(&url));
                controls
                    .game_name_field
                    .setStringValue(&NSString::from_str(&group.name));
                controls.account_name_field.setStringValue(ns_string!(""));
            } else {
                controls.url_field.setStringValue(ns_string!(""));
                controls.game_name_field.setStringValue(ns_string!(""));
                controls.account_name_field.setStringValue(ns_string!(""));
            }
            let has_active_game = !self.ivars().webviews.borrow().is_empty();
            controls.cancel_button.setHidden(!has_active_game);
        }

        self.set_new_tab_error(None);
        *self.ivars().sidebar_notice.borrow_mut() = None;
        self.ivars().showing_new_tab.set(true);
        self.relayout_views();
        self.rebuild_sidebar();
        self.rebuild_status_menu();
        self.update_window_title();
        self.focus_active_surface();
    }

    fn cancel_new_tab_panel(&self) {
        if let Some(selected_id) = self.current_selected_account_id() {
            if self.ivars().webviews.borrow().contains_key(&selected_id) {
                self.set_new_tab_error(None);
                self.ivars().showing_new_tab.set(false);
                self.relayout_views();
                self.rebuild_sidebar();
                self.rebuild_status_menu();
                self.update_window_title();
                self.focus_active_surface();
            }
        }
    }

    fn submit_current_new_tab_form(
        &self,
    ) -> Result<(crate::model::GameGroup, AccountProfile), String> {
        let mtm = MainThreadMarker::from(self);
        let (raw_url, raw_game_name, raw_account_name) = {
            let Some(controls) = self.ivars().new_tab_controls.get() else {
                return Err("painel de nova aba indisponível".into());
            };
            (
                controls.url_field.stringValue().to_string(),
                controls.game_name_field.stringValue().to_string(),
                controls.account_name_field.stringValue().to_string(),
            )
        };

        let game_opt = if raw_game_name.trim().is_empty() {
            None
        } else {
            Some(raw_game_name.as_str())
        };
        let account_opt = if raw_account_name.trim().is_empty() {
            None
        } else {
            Some(raw_account_name.as_str())
        };

        let (result, policy) = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard.as_mut().expect("RuntimeContext indisponível");
            (
                ctx.hub.open_new_tab(&raw_url, game_opt, account_opt),
                ctx.config.scheduling_policy,
            )
        };

        match result {
            Ok((group, account)) => {
                self.set_new_tab_error(None);
                *self.ivars().sidebar_notice.borrow_mut() = None;
                self.create_webview_for_account(mtm, &account, policy);
                self.ivars().showing_new_tab.set(false);
                self.sync_activity_assertion();
                self.sync_view_mode_controls();
                self.rebuild_sidebar();
                self.relayout_views();
                self.rebuild_status_menu();
                self.update_window_title();
                self.focus_active_surface();
                Ok((group, account))
            }
            Err(err) => {
                let message = err.to_string();
                self.set_new_tab_error(Some(message.clone()));
                Err(message)
            }
        }
    }

    fn select_or_activate_account(&self, account_id: Uuid) -> Result<AccountProfile, String> {
        let mtm = MainThreadMarker::from(self);
        let (outcome, policy) = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard.as_mut().expect("RuntimeContext indisponível");
            (
                ctx.hub.select_account(account_id),
                ctx.config.scheduling_policy,
            )
        };

        match outcome {
            Ok(SelectOutcome::Focused(account)) | Ok(SelectOutcome::Activated(account)) => {
                *self.ivars().sidebar_notice.borrow_mut() = None;
                self.set_new_tab_error(None);
                self.create_webview_for_account(mtm, &account, policy);
                self.ivars().showing_new_tab.set(false);
                self.sync_activity_assertion();
                self.sync_view_mode_controls();
                self.rebuild_sidebar();
                self.relayout_views();
                self.rebuild_status_menu();
                self.update_window_title();
                self.focus_active_surface();
                Ok(account)
            }
            Err(err) => {
                let message = err.to_string();
                *self.ivars().sidebar_notice.borrow_mut() = Some(message.clone());
                self.rebuild_sidebar();
                Err(message)
            }
        }
    }

    fn close_account_session(&self, account_id: Uuid) -> Result<AccountProfile, String> {
        let outcome = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard.as_mut().expect("RuntimeContext indisponível");
            ctx.hub.close_session(account_id)
        };

        match outcome {
            Ok(closed) => {
                self.destroy_webview(account_id);
                *self.ivars().sidebar_notice.borrow_mut() = None;
                match closed.next_selected {
                    Some(_) => {
                        self.ivars().showing_new_tab.set(false);
                    }
                    None => {
                        self.open_new_tab_panel(None);
                    }
                }
                self.sync_activity_assertion();
                self.sync_view_mode_controls();
                self.rebuild_sidebar();
                self.relayout_views();
                self.rebuild_status_menu();
                self.update_window_title();
                self.focus_active_surface();
                Ok(closed.closed_account)
            }
            Err(err) => Err(err.to_string()),
        }
    }

    fn delete_account_profile(&self, account_id: Uuid) -> Result<AccountProfile, String> {
        let mtm = MainThreadMarker::from(self);
        let outcome = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard.as_mut().expect("RuntimeContext indisponível");
            ctx.hub.delete_account(account_id)
        };

        match outcome {
            Ok(deleted) => {
                self.destroy_webview(account_id);
                let ns_uuid =
                    NSUUID::from_bytes(*deleted.deleted_account.data_store_uuid.as_bytes());
                let completion = RcBlock::new(|_err: *mut NSError| {});
                unsafe {
                    WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(
                        &ns_uuid,
                        &completion,
                        mtm,
                    );
                }

                *self.ivars().sidebar_notice.borrow_mut() = None;
                match deleted.next_selected {
                    Some(_) => {
                        self.ivars().showing_new_tab.set(false);
                    }
                    None => {
                        self.open_new_tab_panel(None);
                    }
                }
                self.sync_activity_assertion();
                self.sync_view_mode_controls();
                self.rebuild_sidebar();
                self.relayout_views();
                self.rebuild_status_menu();
                self.update_window_title();
                self.focus_active_surface();
                Ok(deleted.deleted_account)
            }
            Err(err) => Err(err.to_string()),
        }
    }

    fn set_new_tab_error(&self, message: Option<String>) {
        *self.ivars().new_tab_error.borrow_mut() = message.clone();
        if let Some(controls) = self.ivars().new_tab_controls.get() {
            match message {
                Some(text) => {
                    controls
                        .error_label
                        .setStringValue(&NSString::from_str(&text));
                    controls.error_box.setHidden(false);
                }
                None => {
                    controls.error_label.setStringValue(ns_string!(""));
                    controls.error_box.setHidden(true);
                }
            }
        }
    }

    fn focus_active_surface(&self) {
        if self.ivars().window_state.get() != WindowState::Visible {
            return;
        }
        let Some(window) = self.ivars().window.get() else {
            return;
        };

        if self.ivars().showing_new_tab.get() {
            if let Some(controls) = self.ivars().new_tab_controls.get() {
                let _ = window.makeFirstResponder(Some(&controls.url_field));
            }
        } else if let Some(selected_id) = self.current_selected_account_id() {
            if let Some(entry) = self.ivars().webviews.borrow().get(&selected_id) {
                if !entry.webview.isHidden() {
                    let _ = window.makeFirstResponder(Some(&entry.webview));
                }
            }
        }
    }

    fn sync_view_mode_controls(&self) {
        let mode = self.ivars().view_mode.get();
        if let Some(sidebar) = self.ivars().sidebar_controls.get() {
            let active_font =
                unsafe { NSFont::systemFontOfSize_weight(12.0, NSFontWeightSemibold) };
            let inactive_font = NSFont::systemFontOfSize(12.0);
            if mode == ViewMode::Focus {
                sidebar.focus_mode_button.setFont(Some(&active_font));
                sidebar
                    .focus_mode_button
                    .setContentTintColor(Some(&NSColor::controlAccentColor()));
                sidebar.grid_mode_button.setFont(Some(&inactive_font));
                sidebar
                    .grid_mode_button
                    .setContentTintColor(Some(&NSColor::secondaryLabelColor()));
            } else {
                sidebar.focus_mode_button.setFont(Some(&inactive_font));
                sidebar
                    .focus_mode_button
                    .setContentTintColor(Some(&NSColor::secondaryLabelColor()));
                sidebar.grid_mode_button.setFont(Some(&active_font));
                sidebar
                    .grid_mode_button
                    .setContentTintColor(Some(&NSColor::controlAccentColor()));
            }
        }

        if let Some(menus) = self.ivars().menu_controls.get() {
            menus.focus_view_item.setState(if mode == ViewMode::Focus {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            menus.grid_view_item.setState(if mode == ViewMode::Grid {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });

            let (active_accounts, selected_id) = {
                let guard = self.ivars().context.borrow();
                match guard.as_ref() {
                    Some(ctx) => (
                        ctx.hub.active_accounts().unwrap_or_default(),
                        ctx.hub.selected_account_id(),
                    ),
                    None => (Vec::new(), None),
                }
            };
            let slots = select_grid_account_ids(&active_accounts, selected_id);
            for (idx, item) in menus.account_slot_items.iter().enumerate() {
                if let Some(acc_id) = slots.get(idx) {
                    if let Some(acc) = active_accounts.iter().find(|a| a.id == *acc_id) {
                        let title = format!("Conta {}: {}", idx + 1, acc.account_name);
                        item.setTitle(&NSString::from_str(&title));
                        item.setState(if selected_id == Some(acc.id) {
                            NSControlStateValueOn
                        } else {
                            NSControlStateValueOff
                        });
                        continue;
                    }
                }
                let fallback = format!("Conta {}", idx + 1);
                item.setTitle(&NSString::from_str(&fallback));
                item.setState(NSControlStateValueOff);
            }
        }
    }

    fn current_selected_account_id(&self) -> Option<Uuid> {
        let guard = self.ivars().context.borrow();
        guard.as_ref().and_then(|ctx| ctx.hub.selected_account_id())
    }

    fn current_main_view_mode_str(&self) -> &'static str {
        if self.ivars().showing_new_tab.get() {
            "new_tab"
        } else {
            match self.ivars().view_mode.get() {
                ViewMode::Focus => "game",
                ViewMode::Grid => "grid",
            }
        }
    }

    fn rebuild_sidebar(&self) {
        let mtm = MainThreadMarker::from(self);
        let Some(sidebar) = self.ivars().sidebar_controls.get() else {
            return;
        };

        let (groups, total_active, active_accounts, selected_id) = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            let groups = ctx.hub.sidebar_groups().unwrap_or_default();
            let active_count = groups.iter().map(|g| g.active_count).sum::<usize>();
            let active_accounts = ctx.hub.active_accounts().unwrap_or_default();
            (
                groups,
                active_count,
                active_accounts,
                ctx.hub.selected_account_id(),
            )
        };

        let mode_suffix = match self.ivars().view_mode.get() {
            ViewMode::Focus => "Foco",
            ViewMode::Grid => "Grade",
        };
        let subtitle_text = match total_active {
            0 => "Nenhuma sessão ativa".to_string(),
            1 => format!("1 sessão ativa · {mode_suffix}"),
            n => format!("{n} sessões ativas · {mode_suffix}"),
        };
        sidebar
            .subtitle_label
            .setStringValue(&NSString::from_str(&subtitle_text));

        let mut account_ids = Vec::new();
        let mut group_ids = Vec::new();
        let mut sidebar_focus_buttons: Vec<Retained<NSButton>> = Vec::new();

        let grid_slots = select_grid_account_ids(&active_accounts, selected_id);
        let is_grid =
            !self.ivars().showing_new_tab.get() && self.ivars().view_mode.get() == ViewMode::Grid;

        let scroll_bounds = sidebar.scroll_view.bounds();
        let doc_width = scroll_bounds.size.width.max(SIDEBAR_WIDTH);
        let doc_view = FlippedView::new_with_frame(
            mtm,
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(doc_width, 100.0)),
        );

        let mut y = 10.0;
        let pad_x = 10.0;
        let inner_w = doc_width - pad_x * 2.0;

        // Banner inline na sidebar (ex.: ao tentar reabrir 5a conta de um jogo já em 4/4)
        if let Some(notice) = self.ivars().sidebar_notice.borrow().clone() {
            let banner_h = 74.0;
            let banner = make_custom_box(
                mtm,
                NSRect::new(NSPoint::new(pad_x, y), NSSize::new(inner_w, banner_h)),
                &NSColor::systemOrangeColor().colorWithAlphaComponent(0.16),
                8.0,
            );
            banner.setBorderWidth(1.0);
            banner.setBorderColor(&NSColor::systemOrangeColor().colorWithAlphaComponent(0.55));

            let label = make_wrapping_label(
                mtm,
                &notice,
                NSRect::new(
                    NSPoint::new(8.0, 8.0),
                    NSSize::new(inner_w - 34.0, banner_h - 14.0),
                ),
                &NSFont::systemFontOfSize(11.0),
                &NSColor::labelColor(),
            );
            banner.addSubview(&label);

            let dismiss = self.make_button(
                mtm,
                "×",
                NSRect::new(NSPoint::new(inner_w - 24.0, 4.0), NSSize::new(20.0, 20.0)),
                sel!(dismissSidebarNotice:),
                -1,
            );
            dismiss.setBordered(false);
            dismiss.setToolTip(Some(ns_string!("Fechar aviso")));
            banner.addSubview(&dismiss);

            doc_view.addSubview(&banner);
            y += banner_h + 10.0;
        }

        if groups.is_empty() {
            let empty_label = make_wrapping_label(
                mtm,
                "Nenhum jogo aberto ainda.\n\nClique em + acima ou pressione ⌘T para abrir uma URL HTTPS em um perfil isolado.",
                NSRect::new(NSPoint::new(16.0, y + 18.0), NSSize::new(doc_width - 32.0, 96.0)),
                &NSFont::systemFontOfSize(12.0),
                &NSColor::secondaryLabelColor(),
            );
            doc_view.addSubview(&empty_label);
            y += 124.0;
        } else {
            let active_view_account = if self.ivars().showing_new_tab.get() {
                None
            } else {
                selected_id
            };

            let group_font = unsafe { NSFont::systemFontOfSize_weight(12.5, NSFontWeightSemibold) };
            let badge_font =
                unsafe { NSFont::monospacedDigitSystemFontOfSize_weight(11.0, NSFontWeightMedium) };

            for group_view in &groups {
                let group_idx = group_ids.len() as isize;
                group_ids.push(group_view.group.id);

                // Cabeçalho do grupo de jogo
                let header_h = 38.0;
                let group_header = NSView::initWithFrame(
                    NSView::alloc(mtm),
                    NSRect::new(NSPoint::new(pad_x, y), NSSize::new(inner_w, header_h)),
                );

                let group_name_label = make_label(
                    mtm,
                    &group_view.group.name,
                    NSRect::new(NSPoint::new(4.0, 2.0), NSSize::new(inner_w - 76.0, 18.0)),
                    &group_font,
                    &NSColor::labelColor(),
                );
                group_name_label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                group_header.addSubview(&group_name_label);

                let origin_label = make_label(
                    mtm,
                    &group_view.group.group_key,
                    NSRect::new(NSPoint::new(4.0, 19.0), NSSize::new(inner_w - 76.0, 15.0)),
                    &NSFont::systemFontOfSize(10.5),
                    &NSColor::secondaryLabelColor(),
                );
                origin_label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                group_header.addSubview(&origin_label);

                let at_limit = group_view.active_count >= group_view.max_concurrent_sessions;
                let badge_text = format!(
                    "{}/{}",
                    group_view.active_count, group_view.max_concurrent_sessions
                );
                let badge_color = if at_limit {
                    NSColor::systemOrangeColor()
                } else {
                    NSColor::secondaryLabelColor()
                };
                let badge_label = make_label(
                    mtm,
                    &badge_text,
                    NSRect::new(NSPoint::new(inner_w - 64.0, 9.0), NSSize::new(34.0, 18.0)),
                    &badge_font,
                    &badge_color,
                );
                badge_label.setAlignment(NSTextAlignment::Right);
                group_header.addSubview(&badge_label);

                let group_add_btn = self.make_button(
                    mtm,
                    "+",
                    NSRect::new(NSPoint::new(inner_w - 26.0, 7.0), NSSize::new(24.0, 22.0)),
                    sel!(openNewTabForGroup:),
                    group_idx,
                );
                group_add_btn.setFont(Some(&NSFont::boldSystemFontOfSize(13.0)));
                let tip = format!("Adicionar conta em {}", group_view.group.name);
                group_add_btn.setToolTip(Some(&NSString::from_str(&tip)));
                group_header.addSubview(&group_add_btn);

                doc_view.addSubview(&group_header);
                y += header_h + 2.0;

                // Contas pertencentes a este jogo
                for account in &group_view.accounts {
                    let acc_idx = account_ids.len() as isize;
                    account_ids.push(account.id);

                    let is_selected = active_view_account == Some(account.id);
                    let slot_pos = grid_slots.iter().position(|id| *id == account.id);
                    let in_visible_grid = is_grid && slot_pos.is_some();

                    let row_h = 32.0;
                    let fill = if is_selected {
                        NSColor::controlAccentColor().colorWithAlphaComponent(0.18)
                    } else if in_visible_grid {
                        NSColor::controlAccentColor().colorWithAlphaComponent(0.08)
                    } else if account.is_active {
                        NSColor::controlBackgroundColor().colorWithAlphaComponent(0.45)
                    } else {
                        NSColor::controlBackgroundColor().colorWithAlphaComponent(0.18)
                    };
                    let row_box = make_custom_box(
                        mtm,
                        NSRect::new(
                            NSPoint::new(pad_x + 4.0, y),
                            NSSize::new(inner_w - 4.0, row_h),
                        ),
                        &fill,
                        6.0,
                    );
                    if is_selected {
                        row_box.setBorderWidth(1.0);
                        row_box.setBorderColor(
                            &NSColor::controlAccentColor().colorWithAlphaComponent(0.55),
                        );
                    } else if in_visible_grid {
                        row_box.setBorderWidth(1.0);
                        row_box.setBorderColor(&NSColor::separatorColor());
                    }

                    let row_w = inner_w - 4.0;
                    let btn_w = if account.is_active {
                        row_w - 56.0
                    } else {
                        row_w - 54.0
                    };
                    let prefix = if account.is_active { "●" } else { "○" };
                    let suffix = if account.is_active {
                        ""
                    } else {
                        " (encerrada)"
                    };
                    let title = format!("{prefix} {}{suffix}", account.account_name);

                    let select_btn = self.make_button(
                        mtm,
                        &title,
                        NSRect::new(NSPoint::new(6.0, 4.0), NSSize::new(btn_w, 24.0)),
                        sel!(selectAccountFromSidebar:),
                        acc_idx,
                    );
                    select_btn.setBordered(false);
                    select_btn.setAlignment(NSTextAlignment::Left);
                    select_btn.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                    if is_selected {
                        select_btn.setFont(Some(&group_font));
                    } else {
                        select_btn.setFont(Some(&NSFont::systemFontOfSize(12.5)));
                    }
                    if !account.is_active {
                        select_btn.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
                    }
                    let short_uuid = &account.data_store_uuid.simple().to_string()[..8];
                    let acc_tip = format!("{} — perfil {}", account.url, short_uuid);
                    select_btn.setToolTip(Some(&NSString::from_str(&acc_tip)));
                    row_box.addSubview(&select_btn);
                    sidebar_focus_buttons.push(select_btn);

                    if account.is_active {
                        if let Some(slot) = slot_pos {
                            let hint = format!("⌘{}", slot + 1);
                            let hint_label = make_label(
                                mtm,
                                &hint,
                                NSRect::new(
                                    NSPoint::new(row_w - 50.0, 7.0),
                                    NSSize::new(24.0, 16.0),
                                ),
                                &NSFont::systemFontOfSize(10.0),
                                &NSColor::secondaryLabelColor(),
                            );
                            hint_label.setAlignment(NSTextAlignment::Right);
                            row_box.addSubview(&hint_label);
                        }

                        let close_btn = self.make_button(
                            mtm,
                            "×",
                            NSRect::new(NSPoint::new(row_w - 24.0, 5.0), NSSize::new(20.0, 22.0)),
                            sel!(closeSessionFromSidebar:),
                            acc_idx,
                        );
                        close_btn.setBordered(false);
                        close_btn.setFont(Some(&NSFont::systemFontOfSize(14.0)));
                        close_btn.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
                        close_btn
                            .setToolTip(Some(ns_string!("Encerrar sessão (mantém perfil salvo)")));
                        row_box.addSubview(&close_btn);
                    } else {
                        let reopen_btn = self.make_button(
                            mtm,
                            "▶",
                            NSRect::new(NSPoint::new(row_w - 48.0, 5.0), NSSize::new(22.0, 22.0)),
                            sel!(selectAccountFromSidebar:),
                            acc_idx,
                        );
                        reopen_btn.setBordered(false);
                        reopen_btn.setFont(Some(&NSFont::systemFontOfSize(10.5)));
                        reopen_btn.setContentTintColor(Some(&NSColor::controlAccentColor()));
                        reopen_btn.setToolTip(Some(ns_string!("Reabrir sessão no perfil salvo")));
                        row_box.addSubview(&reopen_btn);

                        let del_btn = self.make_button(
                            mtm,
                            "⌫",
                            NSRect::new(NSPoint::new(row_w - 24.0, 5.0), NSSize::new(22.0, 22.0)),
                            sel!(deleteAccountFromSidebar:),
                            acc_idx,
                        );
                        del_btn.setBordered(false);
                        del_btn.setFont(Some(&NSFont::systemFontOfSize(11.0)));
                        del_btn.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
                        del_btn.setToolTip(Some(ns_string!("Remover perfil permanentemente")));
                        row_box.addSubview(&del_btn);
                    }

                    doc_view.addSubview(&row_box);
                    y += row_h + 4.0;
                }

                y += 10.0;
            }
        }

        let final_h = y.max(scroll_bounds.size.height);
        doc_view.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(doc_width, final_h),
        ));
        sidebar.scroll_view.setDocumentView(Some(&doc_view));

        // Atualiza cadeia de navegação keyView da sidebar (header -> botões de conta -> header)
        unsafe {
            sidebar
                .add_button
                .setNextKeyView(Some(&sidebar.focus_mode_button));
            sidebar
                .focus_mode_button
                .setNextKeyView(Some(&sidebar.grid_mode_button));
            if let Some(first_btn) = sidebar_focus_buttons.first() {
                sidebar.grid_mode_button.setNextKeyView(Some(first_btn));
                for pair in sidebar_focus_buttons.windows(2) {
                    pair[0].setNextKeyView(Some(&pair[1]));
                }
                if let Some(last_btn) = sidebar_focus_buttons.last() {
                    last_btn.setNextKeyView(Some(&sidebar.add_button));
                }
            } else {
                sidebar
                    .grid_mode_button
                    .setNextKeyView(Some(&sidebar.add_button));
            }
        }

        *self.ivars().sidebar_account_ids.borrow_mut() = account_ids;
        *self.ivars().sidebar_group_ids.borrow_mut() = group_ids;
    }

    fn relayout_views(&self) {
        let Some(main_area) = self.ivars().main_area.get() else {
            return;
        };
        let Some(game_container) = self.ivars().game_container.get() else {
            return;
        };
        let Some(new_tab) = self.ivars().new_tab_controls.get() else {
            return;
        };
        let Some(grid_backdrop) = self.ivars().grid_backdrop.get() else {
            return;
        };
        let Some(grid_tiles) = self.ivars().grid_tiles.get() else {
            return;
        };

        let bounds = main_area.bounds();
        game_container.setFrame(bounds);
        grid_backdrop.setFrame(game_container.bounds());
        new_tab.overlay.setFrame(bounds);

        let card_x = ((bounds.size.width - NEW_TAB_CARD_WIDTH) * 0.5).max(20.0);
        let card_y = ((bounds.size.height - NEW_TAB_CARD_HEIGHT) * 0.5).max(20.0);
        new_tab.card.setFrame(NSRect::new(
            NSPoint::new(card_x, card_y),
            NSSize::new(NEW_TAB_CARD_WIDTH, NEW_TAB_CARD_HEIGHT),
        ));

        let (groups, active_accounts, selected_id) = {
            let guard = self.ivars().context.borrow();
            match guard.as_ref() {
                Some(ctx) => (
                    ctx.hub.sidebar_groups().unwrap_or_default(),
                    ctx.hub.active_accounts().unwrap_or_default(),
                    ctx.hub.selected_account_id(),
                ),
                None => (Vec::new(), Vec::new(), None),
            }
        };

        let window_state = self.ivars().window_state.get();
        let showing_new_tab = self.ivars().showing_new_tab.get();
        let view_mode = self.ivars().view_mode.get();

        let visibility_plan = compute_webview_visibility(
            window_state,
            showing_new_tab,
            view_mode,
            &active_accounts,
            selected_id,
        );

        let grid_ids = select_grid_account_ids(&active_accounts, selected_id);
        *self.ivars().grid_slot_account_ids.borrow_mut() = grid_ids.clone();

        let webviews = self.ivars().webviews.borrow();
        let has_active_game = !webviews.is_empty();
        new_tab.cancel_button.setHidden(!has_active_game);

        if showing_new_tab {
            new_tab.overlay.setHidden(false);
            game_container.setHidden(true);
            grid_backdrop.setHidden(true);
            for tile in grid_tiles {
                tile.container.setHidden(true);
            }
            for entry in webviews.values() {
                entry.webview.setHidden(true);
            }
            return;
        }

        new_tab.overlay.setHidden(true);
        game_container.setHidden(false);

        match view_mode {
            ViewMode::Focus => {
                grid_backdrop.setHidden(true);
                for tile in grid_tiles {
                    tile.container.setHidden(true);
                }
                let full_bounds = game_container.bounds();
                for (id, entry) in webviews.iter() {
                    entry.webview.setFrame(full_bounds);
                    entry.webview.setHidden(visibility_plan.is_hidden(*id));
                }
            }
            ViewMode::Grid => {
                let window_is_visible = window_state == WindowState::Visible;
                grid_backdrop.setHidden(!window_is_visible);

                let group_names: HashMap<Uuid, String> = groups
                    .iter()
                    .map(|g| (g.group.id, g.group.name.clone()))
                    .collect();
                let accounts_by_id: HashMap<Uuid, &AccountProfile> =
                    active_accounts.iter().map(|acc| (acc.id, acc)).collect();

                let container_bounds = game_container.bounds();
                let geoms = compute_grid_tile_rects(
                    container_bounds.size.width,
                    container_bounds.size.height,
                    grid_ids.len(),
                    GRID_PADDING,
                    GRID_GAP,
                    GRID_TILE_HEADER_HEIGHT,
                    GRID_TILE_BORDER_INSET,
                );

                // Oculta todas as WebViews fora da grade (ou todas se janela minimizada/oculta)
                for (id, entry) in webviews.iter() {
                    if visibility_plan.is_hidden(*id) {
                        entry.webview.setHidden(true);
                    }
                }

                for (slot_idx, tile) in grid_tiles.iter().enumerate() {
                    if let (Some(&acc_id), Some(geom)) =
                        (grid_ids.get(slot_idx), geoms.get(slot_idx))
                    {
                        let is_selected = selected_id == Some(acc_id);
                        let tile_ns_rect = to_ns_rect(geom.tile_frame);
                        tile.container.setFrame(tile_ns_rect);
                        tile.container.setHidden(!window_is_visible);

                        if is_selected {
                            tile.container.setBorderWidth(1.5);
                            tile.container
                                .setBorderColor(&NSColor::controlAccentColor());
                        } else {
                            tile.container.setBorderWidth(1.0);
                            tile.container.setBorderColor(&NSColor::separatorColor());
                        }

                        let tile_w = geom.tile_frame.width;
                        let tile_h = geom.tile_frame.height;
                        tile.header_bar.setFrame(NSRect::new(
                            NSPoint::new(0.0, (tile_h - GRID_TILE_HEADER_HEIGHT).max(0.0)),
                            NSSize::new(tile_w, GRID_TILE_HEADER_HEIGHT),
                        ));

                        let focus_w = 56.0;
                        let shortcut_w = 26.0;
                        let title_w = (tile_w - focus_w - shortcut_w - 22.0).max(40.0);
                        tile.select_button.setFrame(NSRect::new(
                            NSPoint::new(8.0, 3.0),
                            NSSize::new(title_w, 22.0),
                        ));
                        tile.shortcut_label.setFrame(NSRect::new(
                            NSPoint::new(8.0 + title_w + 2.0, 5.0),
                            NSSize::new(shortcut_w, 18.0),
                        ));
                        tile.focus_button.setFrame(NSRect::new(
                            NSPoint::new(tile_w - focus_w - 6.0, 3.0),
                            NSSize::new(focus_w, 22.0),
                        ));

                        let label = if let Some(acc) = accounts_by_id.get(&acc_id) {
                            let game_name = group_names
                                .get(&acc.group_id)
                                .map(String::as_str)
                                .unwrap_or("Jogo");
                            format!("● {game_name} · {}", acc.account_name)
                        } else {
                            format!("● Conta {}", slot_idx + 1)
                        };
                        tile.select_button.setTitle(&NSString::from_str(&label));
                        let title_font = if is_selected {
                            unsafe { NSFont::systemFontOfSize_weight(11.5, NSFontWeightSemibold) }
                        } else {
                            unsafe { NSFont::systemFontOfSize_weight(11.5, NSFontWeightMedium) }
                        };
                        tile.select_button.setFont(Some(&title_font));

                        if let Some(entry) = webviews.get(&acc_id) {
                            entry.webview.setFrame(to_ns_rect(geom.webview_frame));
                            entry.webview.setHidden(visibility_plan.is_hidden(acc_id));
                        }
                    } else {
                        tile.container.setHidden(true);
                    }
                }
            }
        }
    }

    fn update_window_title(&self) {
        let Some(window) = self.ivars().window.get() else {
            return;
        };
        let title = if self.ivars().showing_new_tab.get() {
            "Idle Hub — Nova aba".to_string()
        } else {
            let guard = self.ivars().context.borrow();
            let view_mode = self.ivars().view_mode.get();
            match view_mode {
                ViewMode::Focus => {
                    let selected_id = guard.as_ref().and_then(|ctx| ctx.hub.selected_account_id());
                    selected_id
                        .and_then(|sel| {
                            let groups = guard.as_ref()?.hub.sidebar_groups().ok()?;
                            for g in groups {
                                if let Some(acc) = g.accounts.into_iter().find(|a| a.id == sel) {
                                    return Some(format!(
                                        "Idle Hub — {} · {}",
                                        g.group.name, acc.account_name
                                    ));
                                }
                            }
                            None
                        })
                        .unwrap_or_else(|| "Idle Hub".to_string())
                }
                ViewMode::Grid => {
                    let grid_count = self.ivars().grid_slot_account_ids.borrow().len();
                    format!("Idle Hub — Grade ({grid_count} sessões)")
                }
            }
        };
        window.setTitle(&NSString::from_str(&title));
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
                self.relayout_views();
                window.makeKeyAndOrderFront(None);
                let app = NSApplication::sharedApplication(mtm);
                #[allow(deprecated)]
                app.activateIgnoringOtherApps(true);
                self.rebuild_status_menu();
                self.focus_active_surface();
            }
            WindowState::Minimized => {
                // Diretriz #260 / #262: ao minimizar, aplicar setHidden(true) nas WKWebViews mantendo sessões ativas.
                self.ivars().window_state.set(state);
                self.relayout_views();
                if !window.isVisible() {
                    window.orderFront(None);
                }
                if !window.isMiniaturized() {
                    window.miniaturize(None);
                }
                self.rebuild_status_menu();
            }
            WindowState::Hidden => {
                if window.isMiniaturized() {
                    window.deminiaturize(None);
                }
                // Diretriz #260 / #262: ocultar explicitamente todas as WKWebViews antes de orderOut.
                self.ivars().window_state.set(state);
                self.relayout_views();
                window.orderOut(None);
                self.rebuild_status_menu();
            }
        }
    }

    fn sync_activity_assertion(&self) {
        let prevent_app_nap = {
            let guard = self.ivars().context.borrow();
            guard
                .as_ref()
                .map(|ctx| ctx.config.prevent_app_nap)
                .unwrap_or(false)
        };
        let has_active_sessions = !self.ivars().webviews.borrow().is_empty();

        if prevent_app_nap && has_active_sessions {
            let mut slot = self.ivars().activity_token.borrow_mut();
            if slot.is_none() {
                let process_info = NSProcessInfo::processInfo();
                let token = process_info.beginActivityWithOptions_reason(
                    NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
                    ns_string!(
                        "Idle Hub mantém sessões WebKit ativas em segundo plano enquanto o Mac está acordado"
                    ),
                );
                *slot = Some(token);
            }
        } else {
            self.release_activity_assertion();
        }
    }

    fn release_activity_assertion(&self) {
        if let Some(token) = self.ivars().activity_token.borrow_mut().take() {
            let process_info = NSProcessInfo::processInfo();
            unsafe {
                process_info.endActivity(&token);
            }
        }
    }

    fn dispatch_keyboard_shortcut(&self, key: &str, modifiers: &[String]) -> Result<bool, String> {
        let mtm = MainThreadMarker::from(self);
        let Some(window) = self.ivars().window.get() else {
            return Err("janela indisponível".into());
        };
        let app = NSApplication::sharedApplication(mtm);

        let mut flags = NSEventModifierFlags::empty();
        for m in modifiers {
            match m.trim().to_ascii_lowercase().as_str() {
                "command" | "cmd" | "super" => flags |= NSEventModifierFlags::Command,
                "shift" => flags |= NSEventModifierFlags::Shift,
                "option" | "alt" => flags |= NSEventModifierFlags::Option,
                "control" | "ctrl" => flags |= NSEventModifierFlags::Control,
                other => return Err(format!("modificador de teclado inválido '{other}'")),
            }
        }

        let ns_chars = NSString::from_str(key);
        let key_code = macos_keycode_for_key(key);
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown,
            NSPoint::new(0.0, 0.0),
            flags,
            0.0,
            window.windowNumber(),
            None,
            &ns_chars,
            &ns_chars,
            false,
            key_code,
        )
        .ok_or_else(|| "falha ao construir NSEvent de teclado".to_string())?;

        self.ivars().defer_quit_terminate.set(true);
        let handled_by_menu = app
            .mainMenu()
            .map(|menu| menu.performKeyEquivalent(&event))
            .unwrap_or(false);
        let handled = if handled_by_menu {
            true
        } else {
            window.performKeyEquivalent(&event)
        };
        self.ivars().defer_quit_terminate.set(false);
        Ok(handled)
    }

    fn close_window_to_menu_bar(&self) {
        if let Some(window) = self.ivars().window.get() {
            if self.ivars().window_state.get() == WindowState::Visible && window.isVisible() {
                window.performClose(None);
                return;
            }
        }
        self.apply_window_state(WindowState::Hidden);
    }

    fn handle_dock_reopen(&self, has_visible_windows: bool) -> bool {
        if !has_visible_windows || self.ivars().window_state.get() != WindowState::Visible {
            self.apply_window_state(WindowState::Visible);
        }
        true
    }

    fn trigger_status_menu_action(&self, action: &str) -> Result<(), String> {
        let mtm = MainThreadMarker::from(self);
        let status_item = self.ivars().status_item.borrow().clone();
        let Some(status_item) = status_item else {
            return Err("NSStatusItem indisponível".into());
        };
        let Some(menu) = status_item.menu(mtm) else {
            return Err("menu da barra de menus indisponível".into());
        };
        let item_index = self
            .ivars()
            .status_menu_actions
            .borrow()
            .iter()
            .find(|(name, _)| name == action)
            .map(|(_, idx)| *idx)
            .ok_or_else(|| format!("ação '{action}' não encontrada no menu da barra de menus"))?;

        self.ivars().defer_quit_terminate.set(true);
        menu.performActionForItemAtIndex(item_index);
        self.ivars().defer_quit_terminate.set(false);
        Ok(())
    }

    fn advance_key_view(&self, backward: bool) {
        let Some(window) = self.ivars().window.get() else {
            return;
        };
        if let Some(responder) = window.firstResponder() {
            // Quando um NSTextField está em foco, o firstResponder é o field editor (NSTextView)
            // cujo delegate é o próprio NSTextField (é assim que Tab/Shift-Tab navega no AppKit).
            let owner_view: Option<Retained<NSView>> = unsafe {
                let responds: bool = msg_send![&responder, respondsToSelector: sel!(delegate)];
                if responds {
                    let del: Option<Retained<AnyObject>> = msg_send![&responder, delegate];
                    del.and_then(|d| {
                        let is_view: bool = msg_send![&d, isKindOfClass: NSView::class()];
                        if is_view {
                            Some(Retained::cast_unchecked::<NSView>(d))
                        } else {
                            None
                        }
                    })
                } else {
                    None
                }
            };
            if let Some(view) = owner_view {
                if backward {
                    window.selectKeyViewPrecedingView(&view);
                } else {
                    window.selectKeyViewFollowingView(&view);
                }
                return;
            }
        }
        if backward {
            window.selectPreviousKeyView(None);
        } else {
            window.selectNextKeyView(None);
        }
    }

    fn describe_first_responder(&self) -> String {
        let Some(window) = self.ivars().window.get() else {
            return "none".to_string();
        };
        let Some(responder) = window.firstResponder() else {
            return "none".to_string();
        };

        let resp_ptr: *const AnyObject = (&*responder as *const _) as *const AnyObject;
        let delegate_ptr: Option<*const AnyObject> = unsafe {
            let responds: bool = msg_send![&responder, respondsToSelector: sel!(delegate)];
            if responds {
                let del: Option<Retained<AnyObject>> = msg_send![&responder, delegate];
                del.map(|d| &*d as *const AnyObject)
            } else {
                None
            }
        };

        let matches_view = |view: &NSView| -> bool {
            let view_ptr: *const AnyObject = (view as *const NSView).cast();
            std::ptr::eq(resp_ptr, view_ptr)
                || delegate_ptr.is_some_and(|d| std::ptr::eq(d, view_ptr))
        };

        if let Some(nt) = self.ivars().new_tab_controls.get() {
            if matches_view(&nt.url_field) {
                return "url_field".to_string();
            }
            if matches_view(&nt.game_name_field) {
                return "game_name_field".to_string();
            }
            if matches_view(&nt.account_name_field) {
                return "account_name_field".to_string();
            }
            if matches_view(&nt.cancel_button) {
                return "cancel_button".to_string();
            }
            if matches_view(&nt.submit_button) {
                return "submit_button".to_string();
            }
        }

        if let Some(sb) = self.ivars().sidebar_controls.get() {
            if matches_view(&sb.add_button) {
                return "sidebar_add_button".to_string();
            }
            if matches_view(&sb.focus_mode_button) {
                return "sidebar_focus_button".to_string();
            }
            if matches_view(&sb.grid_mode_button) {
                return "sidebar_grid_button".to_string();
            }
        }

        let is_view: bool = unsafe { msg_send![&responder, isKindOfClass: NSView::class()] };
        for (id, entry) in self.ivars().webviews.borrow().iter() {
            if matches_view(&entry.webview) {
                return format!("webview:{id}");
            }
            if is_view {
                let resp_view: &NSView = unsafe { &*((&*responder as *const _) as *const NSView) };
                if resp_view.isDescendantOf(&entry.webview) {
                    return format!("webview:{id}");
                }
            }
        }

        let win_ptr: *const AnyObject = (&**window as *const NSWindow).cast();
        if std::ptr::eq(resp_ptr, win_ptr) {
            return "window".to_string();
        }

        format!("other:{}", responder.class().name().to_string_lossy())
    }

    fn describe_new_tab_key_view_chain(&self) -> Vec<String> {
        let Some(nt) = self.ivars().new_tab_controls.get() else {
            return Vec::new();
        };

        let identify = |view: &NSView| -> String {
            let ptr = view as *const NSView;
            if std::ptr::eq(ptr, (&*nt.url_field) as *const _ as *const NSView) {
                "url_field".to_string()
            } else if std::ptr::eq(ptr, (&*nt.game_name_field) as *const _ as *const NSView) {
                "game_name_field".to_string()
            } else if std::ptr::eq(ptr, (&*nt.account_name_field) as *const _ as *const NSView) {
                "account_name_field".to_string()
            } else if std::ptr::eq(ptr, (&*nt.cancel_button) as *const _ as *const NSView) {
                "cancel_button".to_string()
            } else if std::ptr::eq(ptr, (&*nt.submit_button) as *const _ as *const NSView) {
                "submit_button".to_string()
            } else {
                "other".to_string()
            }
        };

        let mut chain = Vec::new();
        let start: Retained<NSView> =
            Retained::into_super(Retained::into_super(nt.url_field.clone()));
        let mut current = Some(start.clone());
        for _ in 0..8 {
            let Some(view) = current else {
                break;
            };
            chain.push(identify(&view));
            let next = unsafe { view.nextKeyView() };
            if let Some(ref next_view) = next {
                if std::ptr::eq((&**next_view) as *const NSView, (&*start) as *const NSView) {
                    break;
                }
            }
            current = next;
        }
        chain
    }

    fn collect_main_menu_shortcuts(&self) -> Vec<Value> {
        let mtm = MainThreadMarker::from(self);
        let app = NSApplication::sharedApplication(mtm);
        let Some(main_menu) = app.mainMenu() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let top_items = main_menu.itemArray();
        for top in top_items.iter() {
            let Some(sub) = top.submenu() else {
                continue;
            };
            let menu_name = sub.title().to_string();
            for item in sub.itemArray().iter() {
                let key = item.keyEquivalent().to_string();
                if key.is_empty() {
                    continue;
                }
                let mods = item.keyEquivalentModifierMask();
                let mut mod_list = Vec::new();
                if mods.contains(NSEventModifierFlags::Command) {
                    mod_list.push("command");
                }
                if mods.contains(NSEventModifierFlags::Shift) {
                    mod_list.push("shift");
                }
                if mods.contains(NSEventModifierFlags::Option) {
                    mod_list.push("option");
                }
                if mods.contains(NSEventModifierFlags::Control) {
                    mod_list.push("control");
                }
                out.push(json!({
                    "menu": menu_name,
                    "title": item.title().to_string(),
                    "key": key,
                    "modifiers": mod_list,
                }));
            }
        }
        out
    }

    fn collect_status_menu_titles(&self) -> Vec<String> {
        let mtm = MainThreadMarker::from(self);
        let status_item = self.ivars().status_item.borrow().clone();
        let Some(status_item) = status_item else {
            return Vec::new();
        };
        let Some(menu) = status_item.menu(mtm) else {
            return Vec::new();
        };
        menu.itemArray()
            .iter()
            .filter(|item| !item.isSeparatorItem())
            .map(|item| item.title().to_string())
            .collect()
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
            ControlCommand::OpenNewTabPanel { group_id } => {
                let parsed = match group_id {
                    Some(raw) => match Uuid::parse_str(&raw) {
                        Ok(id) => Some(id),
                        Err(err) => {
                            let _ = envelope
                                .reply_tx
                                .send(ControlResponse::err(format!("group_id inválido: {err}")));
                            return;
                        }
                    },
                    None => None,
                };
                self.open_new_tab_panel(parsed);
                let _ = envelope
                    .reply_tx
                    .send(ControlResponse::ok(self.build_status_json()));
            }
            ControlCommand::CancelNewTab => {
                self.cancel_new_tab_panel();
                let _ = envelope
                    .reply_tx
                    .send(ControlResponse::ok(self.build_status_json()));
            }
            ControlCommand::SubmitNewTab {
                url,
                game_name,
                account_name,
            } => {
                if !self.ivars().showing_new_tab.get() {
                    self.open_new_tab_panel(None);
                }
                if let Some(controls) = self.ivars().new_tab_controls.get() {
                    controls.url_field.setStringValue(&NSString::from_str(&url));
                    controls
                        .game_name_field
                        .setStringValue(&NSString::from_str(game_name.as_deref().unwrap_or("")));
                    controls
                        .account_name_field
                        .setStringValue(&NSString::from_str(account_name.as_deref().unwrap_or("")));
                }

                match self.submit_current_new_tab_form() {
                    Ok((group, account)) => {
                        let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                            "group": group,
                            "account": account,
                            "status": self.build_status_json()
                        })));
                    }
                    Err(err_msg) => {
                        let _ = envelope.reply_tx.send(ControlResponse::err(err_msg));
                    }
                }
            }
            ControlCommand::SelectAccount { account_id } => {
                let Ok(uuid) = Uuid::parse_str(&account_id) else {
                    let _ = envelope
                        .reply_tx
                        .send(ControlResponse::err("account_id UUID inválido"));
                    return;
                };
                match self.select_or_activate_account(uuid) {
                    Ok(account) => {
                        let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                            "account": account,
                            "status": self.build_status_json()
                        })));
                    }
                    Err(err_msg) => {
                        let _ = envelope.reply_tx.send(ControlResponse::err(err_msg));
                    }
                }
            }
            ControlCommand::SetViewMode { mode } => match ViewMode::parse(&mode) {
                Ok(parsed) => match self.set_view_mode(parsed, true) {
                    Ok(applied) => {
                        let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                            "view_mode": applied.as_str(),
                            "status": self.build_status_json()
                        })));
                    }
                    Err(err) => {
                        let _ = envelope.reply_tx.send(ControlResponse::err(err));
                    }
                },
                Err(err) => {
                    let _ = envelope.reply_tx.send(ControlResponse::err(err));
                }
            },
            ControlCommand::ToggleViewMode => {
                let next = self.ivars().view_mode.get().toggle();
                match self.set_view_mode(next, true) {
                    Ok(applied) => {
                        let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                            "view_mode": applied.as_str(),
                            "status": self.build_status_json()
                        })));
                    }
                    Err(err) => {
                        let _ = envelope.reply_tx.send(ControlResponse::err(err));
                    }
                }
            }
            ControlCommand::SelectGridTile { slot_index } => {
                match self.select_grid_tile(slot_index, false) {
                    Ok(account) => {
                        let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                            "account": account,
                            "status": self.build_status_json()
                        })));
                    }
                    Err(err) => {
                        let _ = envelope.reply_tx.send(ControlResponse::err(err));
                    }
                }
            }
            ControlCommand::FocusGridTile { slot_index } => {
                match self.select_grid_tile(slot_index, true) {
                    Ok(account) => {
                        let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                            "account": account,
                            "status": self.build_status_json()
                        })));
                    }
                    Err(err) => {
                        let _ = envelope.reply_tx.send(ControlResponse::err(err));
                    }
                }
            }
            ControlCommand::TriggerShortcut { key, modifiers } => {
                match self.dispatch_keyboard_shortcut(&key, &modifiers) {
                    Ok(handled) => {
                        let quitting = self.ivars().is_terminating.get();
                        let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                            "handled": handled,
                            "quitting": quitting,
                            "closed_webviews": self.ivars().last_shutdown_closed_webviews.get(),
                            "status": self.build_status_json()
                        })));
                    }
                    Err(err) => {
                        let _ = envelope.reply_tx.send(ControlResponse::err(err));
                    }
                }
            }
            ControlCommand::TriggerMenuBarItem { action } => {
                match self.trigger_status_menu_action(&action) {
                    Ok(()) => {
                        let quitting = self.ivars().is_terminating.get();
                        let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                            "action": action,
                            "quitting": quitting,
                            "closed_webviews": self.ivars().last_shutdown_closed_webviews.get(),
                            "status": self.build_status_json()
                        })));
                    }
                    Err(err) => {
                        let _ = envelope.reply_tx.send(ControlResponse::err(err));
                    }
                }
            }
            ControlCommand::TriggerWindowCloseButton => {
                self.close_window_to_menu_bar();
                let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                    "status": self.build_status_json()
                })));
            }
            ControlCommand::TriggerDockReopen => {
                let has_visible = self
                    .ivars()
                    .window
                    .get()
                    .map(|w| w.isVisible() && !w.isMiniaturized())
                    .unwrap_or(false);
                let _ = self.handle_dock_reopen(has_visible);
                let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                    "status": self.build_status_json()
                })));
            }
            ControlCommand::AdvanceKeyView { backward } => {
                self.advance_key_view(backward);
                let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                    "first_responder": self.describe_first_responder(),
                    "status": self.build_status_json()
                })));
            }
            ControlCommand::CloseSession { account_id } => {
                let Ok(uuid) = Uuid::parse_str(&account_id) else {
                    let _ = envelope
                        .reply_tx
                        .send(ControlResponse::err("account_id UUID inválido"));
                    return;
                };
                match self.close_account_session(uuid) {
                    Ok(account) => {
                        let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                            "closed_account": account,
                            "status": self.build_status_json()
                        })));
                    }
                    Err(err_msg) => {
                        let _ = envelope.reply_tx.send(ControlResponse::err(err_msg));
                    }
                }
            }
            ControlCommand::DeleteAccount { account_id } => {
                let Ok(uuid) = Uuid::parse_str(&account_id) else {
                    let _ = envelope
                        .reply_tx
                        .send(ControlResponse::err("account_id UUID inválido"));
                    return;
                };
                match self.delete_account_profile(uuid) {
                    Ok(account) => {
                        let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                            "deleted_account": account,
                            "status": self.build_status_json()
                        })));
                    }
                    Err(err_msg) => {
                        let _ = envelope.reply_tx.send(ControlResponse::err(err_msg));
                    }
                }
            }
            ControlCommand::Window { state } => match WindowState::parse(&state) {
                Ok(parsed) => {
                    self.apply_window_state(parsed);
                    let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                        "window_state": self.ivars().window_state.get().as_str(),
                        "status": self.build_status_json()
                    })));
                }
                Err(err) => {
                    let _ = envelope.reply_tx.send(ControlResponse::err(err));
                }
            },
            ControlCommand::EvalJs { account_id, script } => {
                let Ok(uuid) = Uuid::parse_str(&account_id) else {
                    let _ = envelope
                        .reply_tx
                        .send(ControlResponse::err("account_id UUID inválido"));
                    return;
                };
                let webview = self
                    .ivars()
                    .webviews
                    .borrow()
                    .get(&uuid)
                    .map(|entry| entry.webview.clone());
                let Some(webview) = webview else {
                    let _ = envelope.reply_tx.send(ControlResponse::err(format!(
                        "conta {account_id} não possui WebView ativa"
                    )));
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
                let closed_webviews = self.quit_app_cleanly(true);
                let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                    "quitting": true,
                    "closed_webviews": closed_webviews,
                    "active_webviews_count": self.ivars().webviews.borrow().len(),
                    "activity_assertion_active": self.ivars().activity_token.borrow().is_some(),
                })));
            }
        }
    }

    fn build_status_json(&self) -> Value {
        let (config, groups, selected_id) = {
            let guard = self.ivars().context.borrow();
            match guard.as_ref() {
                Some(ctx) => (
                    Some(ctx.config.clone()),
                    ctx.hub.sidebar_groups().unwrap_or_default(),
                    ctx.hub.selected_account_id(),
                ),
                None => (None, Vec::new(), None),
            }
        };

        let webviews = self.ivars().webviews.borrow();
        let groups_json: Vec<Value> = groups
            .iter()
            .map(|g| serialize_group_view(g, &webviews))
            .collect();

        let (window_visible, window_miniaturized) = self
            .ivars()
            .window
            .get()
            .map(|w| (w.isVisible(), w.isMiniaturized()))
            .unwrap_or((false, false));

        let main_area_visible_webviews = webviews
            .values()
            .filter(|w| !w.webview.isHidden())
            .map(|w| w.account_id.to_string())
            .collect::<Vec<_>>();

        let grid_slot_ids = self.ivars().grid_slot_account_ids.borrow().clone();
        let grid_tiles_json: Vec<Value> = self
            .ivars()
            .grid_tiles
            .get()
            .map(|tiles| {
                grid_slot_ids
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, acc_id)| {
                        let tile = tiles.get(idx)?;
                        let tile_frame = tile.container.frame();
                        let wv_frame = webviews.get(acc_id).map(|w| w.webview.frame());
                        Some(json!({
                            "slot_index": idx,
                            "account_id": acc_id.to_string(),
                            "selected": selected_id == Some(*acc_id),
                            "hidden": tile.container.isHidden(),
                            "tile_frame": ns_rect_to_json(tile_frame),
                            "webview_frame": wv_frame.map(ns_rect_to_json),
                        }))
                    })
                    .collect()
            })
            .unwrap_or_default();

        json!({
            "pid": std::process::id(),
            "db_path": config.as_ref().map(|c| c.db_path.display().to_string()),
            "scheduling_policy": config.as_ref().map(|c| c.scheduling_policy.as_str()),
            "prevent_app_nap": config.as_ref().map(|c| c.prevent_app_nap).unwrap_or(false),
            "activity_assertion_active": self.ivars().activity_token.borrow().is_some(),
            "window_state": self.ivars().window_state.get().as_str(),
            "window_visible": window_visible,
            "window_miniaturized": window_miniaturized,
            "view_mode": self.ivars().view_mode.get().as_str(),
            "main_view_mode": self.current_main_view_mode_str(),
            "selected_account_id": selected_id.map(|id| id.to_string()),
            "active_webviews_count": webviews.len(),
            "visible_webview_account_ids": main_area_visible_webviews,
            "grid_visible_account_ids": grid_slot_ids.iter().map(|id| id.to_string()).collect::<Vec<_>>(),
            "grid_tiles": grid_tiles_json,
            "status_item_installed": self.ivars().status_item.borrow().is_some(),
            "status_menu_titles": self.collect_status_menu_titles(),
            "main_menu_shortcuts": self.collect_main_menu_shortcuts(),
            "first_responder": self.describe_first_responder(),
            "new_tab_key_view_chain": self.describe_new_tab_key_view_chain(),
            "new_tab_error": self.ivars().new_tab_error.borrow().clone(),
            "sidebar_notice": self.ivars().sidebar_notice.borrow().clone(),
            "sidebar_groups": groups_json,
        })
    }
}

fn serialize_group_view(
    group_view: &GameGroupView,
    webviews: &HashMap<Uuid, ActiveWebView>,
) -> Value {
    let accounts_json: Vec<Value> = group_view
        .accounts
        .iter()
        .map(|acc| {
            let wv = webviews.get(&acc.id);
            let (
                has_webview,
                webview_instance_id,
                webview_hidden,
                webview_frame,
                web_pid,
                current_url,
                webview_uuid,
            ) = match wv {
                Some(entry) => {
                    let web_pid: i32 = unsafe {
                        let responds: bool = msg_send![
                            &entry.webview,
                            respondsToSelector: sel!(_webProcessIdentifier)
                        ];
                        if responds {
                            msg_send![&entry.webview, _webProcessIdentifier]
                        } else {
                            0
                        }
                    };
                    let loaded_url = unsafe {
                        entry
                            .webview
                            .URL()
                            .and_then(|u| u.absoluteString())
                            .map(|s| s.to_string())
                    };
                    (
                        true,
                        Some(entry.instance_id),
                        Some(entry.webview.isHidden()),
                        Some(ns_rect_to_json(entry.webview.frame())),
                        web_pid,
                        loaded_url.unwrap_or_else(|| entry.url.clone()),
                        Some(entry.data_store_uuid.to_string()),
                    )
                }
                None => (false, None, None, None, 0, acc.url.clone(), None),
            };
            json!({
                "id": acc.id.to_string(),
                "account_name": acc.account_name,
                "url": acc.url,
                "current_url": current_url,
                "data_store_uuid": acc.data_store_uuid.to_string(),
                "webview_data_store_uuid": webview_uuid,
                "is_active": acc.is_active,
                "has_webview": has_webview,
                "webview_instance_id": webview_instance_id,
                "webview_hidden": webview_hidden,
                "webview_frame": webview_frame,
                "web_content_pid": web_pid,
            })
        })
        .collect();

    json!({
        "id": group_view.group.id.to_string(),
        "group_key": group_view.group.group_key,
        "name": group_view.group.name,
        "active_count": group_view.active_count,
        "max_concurrent_sessions": group_view.max_concurrent_sessions,
        "accounts": accounts_json,
    })
}

fn to_ns_rect(rect: RectF) -> NSRect {
    NSRect::new(
        NSPoint::new(rect.x, rect.y),
        NSSize::new(rect.width, rect.height),
    )
}

fn ns_rect_to_json(rect: NSRect) -> Value {
    json!({
        "x": rect.origin.x,
        "y": rect.origin.y,
        "width": rect.size.width,
        "height": rect.size.height,
    })
}

fn macos_keycode_for_key(key: &str) -> u16 {
    match key.to_ascii_lowercase().as_str() {
        "a" => 0,
        "c" => 8,
        "g" => 5,
        "m" => 46,
        "q" => 12,
        "t" => 17,
        "v" => 9,
        "w" => 13,
        "x" => 7,
        "z" => 6,
        "1" => 18,
        "2" => 19,
        "3" => 20,
        "4" => 21,
        "[" => 33,
        "]" => 30,
        "\u{1b}" => 53,
        "\r" => 36,
        "\t" => 48,
        _ => 0,
    }
}

fn make_custom_box(
    mtm: MainThreadMarker,
    frame: NSRect,
    fill_color: &NSColor,
    corner_radius: f64,
) -> Retained<NSBox> {
    let bx = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
    bx.setBoxType(NSBoxType::Custom);
    bx.setTitlePosition(NSTitlePosition::NoTitle);
    bx.setBorderWidth(0.0);
    bx.setFillColor(fill_color);
    bx.setCornerRadius(corner_radius);
    bx
}

fn make_label(
    mtm: MainThreadMarker,
    text: &str,
    frame: NSRect,
    font: &NSFont,
    color: &NSColor,
) -> Retained<NSTextField> {
    let field = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    field.setFrame(frame);
    field.setFont(Some(font));
    field.setTextColor(Some(color));
    field
}

fn make_wrapping_label(
    mtm: MainThreadMarker,
    text: &str,
    frame: NSRect,
    font: &NSFont,
    color: &NSColor,
) -> Retained<NSTextField> {
    let field = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    field.setFrame(frame);
    field.setFont(Some(font));
    field.setTextColor(Some(color));
    field.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
    field
}

fn make_input_field(
    mtm: MainThreadMarker,
    placeholder: &str,
    frame: NSRect,
) -> Retained<NSTextField> {
    let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), frame);
    field.setEditable(true);
    field.setSelectable(true);
    field.setBezeled(true);
    field.setDrawsBackground(true);
    field.setFont(Some(&NSFont::systemFontOfSize(13.0)));
    field.setPlaceholderString(Some(&NSString::from_str(placeholder)));
    field
}

fn schedule_terminate_on_main() {
    unsafe {
        dispatch_async_f(
            std::ptr::addr_of!(_dispatch_main_q),
            std::ptr::null_mut(),
            quit_on_main,
        );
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

pub fn run(config: AppConfig) -> Result<(), String> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| "a interface AppKit deve ser iniciada na thread principal".to_string())?;

    let hub = HubManager::open(&config.db_path).map_err(|err| {
        format!(
            "falha ao abrir banco SQLite {}: {err}",
            config.db_path.display()
        )
    })?;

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
        hub,
        command_rx,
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

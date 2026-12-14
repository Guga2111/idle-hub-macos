use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSAutoresizingMaskOptions,
    NSBackingStoreType, NSBezelStyle, NSBorderType, NSBox, NSBoxType, NSButton, NSColor,
    NSEventModifierFlags, NSFont, NSFontWeightMedium, NSFontWeightSemibold, NSLineBreakMode,
    NSMenu, NSMenuItem, NSScrollView, NSStatusBar, NSStatusItem, NSTextAlignment, NSTextField,
    NSTitlePosition, NSVariableStatusItemLength, NSView, NSWindow, NSWindowDelegate,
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
use uuid::Uuid;

use crate::config::{AppConfig, SchedulingPolicy, WindowState};
use crate::control::{ControlCommand, ControlEnvelope, ControlResponse, ControlServer};
use crate::hub::{HubManager, SelectOutcome};
use crate::model::{AccountProfile, GameGroupView};

const SIDEBAR_WIDTH: f64 = 276.0;
const SIDEBAR_HEADER_HEIGHT: f64 = 58.0;
const NEW_TAB_CARD_WIDTH: f64 = 540.0;
const NEW_TAB_CARD_HEIGHT: f64 = 420.0;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MainViewMode {
    Game(Uuid),
    NewTab,
}

impl MainViewMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Game(_) => "game",
            Self::NewTab => "new_tab",
        }
    }
}

struct ActiveWebView {
    account_id: Uuid,
    data_store_uuid: Uuid,
    url: String,
    webview: Retained<WKWebView>,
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
}

struct SidebarControls {
    subtitle_label: Retained<NSTextField>,
    scroll_view: Retained<NSScrollView>,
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
    new_tab_controls: OnceCell<NewTabControls>,
    status_item: OnceCell<Retained<NSStatusItem>>,
    webviews: RefCell<HashMap<Uuid, ActiveWebView>>,
    sidebar_account_ids: RefCell<Vec<Uuid>>,
    sidebar_group_ids: RefCell<Vec<Uuid>>,
    main_view_mode: Cell<MainViewMode>,
    window_state: Cell<WindowState>,
    new_tab_error: RefCell<Option<String>>,
    sidebar_notice: RefCell<Option<String>>,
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
            self.ivars().webviews.borrow_mut().clear();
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
            self.relayout_views();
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

        #[unsafe(method(openNewTab:))]
        fn action_open_new_tab(&self, _sender: Option<&AnyObject>) {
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
            if let MainViewMode::Game(account_id) = self.ivars().main_view_mode.get() {
                let _ = self.close_account_session(account_id);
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
            let mtm = MainThreadMarker::from(self);
            let app = NSApplication::sharedApplication(mtm);
            app.terminate(None);
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker, context: RuntimeContext) -> Retained<Self> {
        let initial_window_state = context.config.initial_window_state;
        let initial_mode = context
            .hub
            .selected_account_id()
            .map(MainViewMode::Game)
            .unwrap_or(MainViewMode::NewTab);

        let this = Self::alloc(mtm).set_ivars(AppDelegateIvars {
            context: RefCell::new(Some(context)),
            window: OnceCell::new(),
            sidebar_controls: OnceCell::new(),
            main_area: OnceCell::new(),
            game_container: OnceCell::new(),
            new_tab_controls: OnceCell::new(),
            status_item: OnceCell::new(),
            webviews: RefCell::new(HashMap::new()),
            sidebar_account_ids: RefCell::new(Vec::new()),
            sidebar_group_ids: RefCell::new(Vec::new()),
            main_view_mode: Cell::new(initial_mode),
            window_state: Cell::new(initial_window_state),
            new_tab_error: RefCell::new(None),
            sidebar_notice: RefCell::new(None),
            activity_token: RefCell::new(None),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn setup_runtime(&self) {
        let mtm = MainThreadMarker::from(self);
        let (config, restored_active_accounts) = {
            let guard = self.ivars().context.borrow();
            let ctx = guard.as_ref().expect("RuntimeContext indisponível");
            let active = ctx.hub.active_accounts().unwrap_or_default();
            (ctx.config.clone(), active)
        };

        self.setup_main_menu(mtm);
        self.setup_status_item(mtm);
        self.setup_window(mtm);

        for account in &restored_active_accounts {
            self.create_webview_for_account(mtm, account, config.scheduling_policy);
        }

        if let Some(selected_id) = self.current_selected_account_id() {
            self.ivars()
                .main_view_mode
                .set(MainViewMode::Game(selected_id));
        } else {
            self.ivars().main_view_mode.set(MainViewMode::NewTab);
        }

        self.sync_activity_assertion();
        self.rebuild_sidebar();
        self.relayout_views();
        self.update_window_title();
        self.apply_window_state(config.initial_window_state);

        if self.ivars().main_view_mode.get() == MainViewMode::NewTab {
            self.focus_url_field();
        }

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

        let close_tab_item = self.make_menu_item(
            mtm,
            "Encerrar sessão atual",
            sel!(closeSelectedSession:),
            "w",
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            Some(self),
        );
        tabs_menu.addItem(&close_tab_item);
        tabs_menu_item.setSubmenu(Some(&tabs_menu));
        main_menu.addItem(&tabs_menu_item);

        // Menu Editar (First Responder para ⌘C/⌘V/⌘X/⌘A funcionarem em NSTextField e WKWebView)
        let edit_menu_item = NSMenuItem::new(mtm);
        let edit_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Editar"));
        for (title, action, key, mods) in [
            ("Desfazer", sel!(undo:), "z", NSEventModifierFlags::Command),
            (
                "Refazer",
                sel!(redo:),
                "z",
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

        app.setMainMenu(Some(&main_menu));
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
        }

        let menu = NSMenu::new(mtm);
        let show_item = self.make_menu_item(
            mtm,
            "Mostrar janela",
            sel!(showWindow:),
            "",
            NSEventModifierFlags::empty(),
            Some(self),
        );
        menu.addItem(&show_item);

        let new_tab_item = self.make_menu_item(
            mtm,
            "Nova aba de jogo",
            sel!(openNewTab:),
            "",
            NSEventModifierFlags::empty(),
            Some(self),
        );
        menu.addItem(&new_tab_item);

        menu.addItem(&NSMenuItem::separatorItem(mtm));

        let quit_item = self.make_menu_item(
            mtm,
            "Sair do Idle Hub",
            sel!(quitApp:),
            "q",
            NSEventModifierFlags::Command,
            Some(self),
        );
        menu.addItem(&quit_item);

        status_item.setMenu(Some(&menu));
        let _ = self.ivars().status_item.set(status_item);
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

        // Cabeçalho da sidebar com título e botão +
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
            NSRect::new(NSPoint::new(16.0, 28.0), NSSize::new(180.0, 22.0)),
            &NSFont::boldSystemFontOfSize(15.0),
            &NSColor::labelColor(),
        );
        header.addSubview(&title_label);

        let subtitle_label = make_label(
            mtm,
            "0 sessões ativas",
            NSRect::new(NSPoint::new(16.0, 10.0), NSSize::new(190.0, 16.0)),
            &NSFont::systemFontOfSize(11.0),
            &NSColor::secondaryLabelColor(),
        );
        header.addSubview(&subtitle_label);

        let add_btn = self.make_button(
            mtm,
            "+",
            NSRect::new(
                NSPoint::new(SIDEBAR_WIDTH - 46.0, 15.0),
                NSSize::new(32.0, 28.0),
            ),
            sel!(openNewTab:),
            -1,
        );
        add_btn.setFont(Some(&NSFont::boldSystemFontOfSize(16.0)));
        add_btn.setToolTip(Some(ns_string!("Nova aba de jogo (⌘T)")));
        header.addSubview(&add_btn);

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

        // Área principal (100% jogo selecionado OU painel Nova Aba)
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

        // Container exclusivo para WKWebViews (preenche 100% da área principal)
        let game_container = NSView::initWithFrame(NSView::alloc(mtm), main_area.bounds());
        game_container.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        game_container.setWantsLayer(true);
        main_area.addSubview(&game_container);

        // Painel nativo de Nova Aba (+)
        let new_tab_controls = self.build_new_tab_panel(mtm, main_area.bounds());
        main_area.addSubview(&new_tab_controls.overlay);

        let _ = self.ivars().sidebar_controls.set(SidebarControls {
            subtitle_label,
            scroll_view,
        });
        let _ = self.ivars().main_area.set(main_area);
        let _ = self.ivars().game_container.set(game_container);
        let _ = self.ivars().new_tab_controls.set(new_tab_controls);
        let _ = self.ivars().window.set(window);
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
        webview.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        webview.setHidden(true);
        container.addSubview(&webview);

        let ns_url_str = NSString::from_str(&account.url);
        if let Some(ns_url) = NSURL::URLWithString(&ns_url_str) {
            let request = NSURLRequest::requestWithURL(&ns_url);
            let _ = unsafe { webview.loadRequest(&request) };
        }

        self.ivars().webviews.borrow_mut().insert(
            account.id,
            ActiveWebView {
                account_id: account.id,
                data_store_uuid: account.data_store_uuid,
                url: account.url.clone(),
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
        self.ivars().main_view_mode.set(MainViewMode::NewTab);
        self.relayout_views();
        self.rebuild_sidebar();
        self.update_window_title();
        self.focus_url_field();
    }

    fn cancel_new_tab_panel(&self) {
        if let Some(selected_id) = self.current_selected_account_id() {
            if self.ivars().webviews.borrow().contains_key(&selected_id) {
                self.set_new_tab_error(None);
                self.ivars()
                    .main_view_mode
                    .set(MainViewMode::Game(selected_id));
                self.relayout_views();
                self.rebuild_sidebar();
                self.update_window_title();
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
                self.ivars()
                    .main_view_mode
                    .set(MainViewMode::Game(account.id));
                self.sync_activity_assertion();
                self.rebuild_sidebar();
                self.relayout_views();
                self.update_window_title();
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
            Ok(SelectOutcome::Focused(account)) => {
                *self.ivars().sidebar_notice.borrow_mut() = None;
                self.create_webview_for_account(mtm, &account, policy);
                self.ivars()
                    .main_view_mode
                    .set(MainViewMode::Game(account.id));
                self.sync_activity_assertion();
                self.rebuild_sidebar();
                self.relayout_views();
                self.update_window_title();
                Ok(account)
            }
            Ok(SelectOutcome::Activated(account)) => {
                *self.ivars().sidebar_notice.borrow_mut() = None;
                self.create_webview_for_account(mtm, &account, policy);
                self.ivars()
                    .main_view_mode
                    .set(MainViewMode::Game(account.id));
                self.sync_activity_assertion();
                self.rebuild_sidebar();
                self.relayout_views();
                self.update_window_title();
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
                    Some(next_id) => {
                        self.ivars().main_view_mode.set(MainViewMode::Game(next_id));
                    }
                    None => {
                        self.open_new_tab_panel(None);
                    }
                }
                self.sync_activity_assertion();
                self.rebuild_sidebar();
                self.relayout_views();
                self.update_window_title();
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
                    Some(next_id) => {
                        self.ivars().main_view_mode.set(MainViewMode::Game(next_id));
                    }
                    None => {
                        self.open_new_tab_panel(None);
                    }
                }
                self.sync_activity_assertion();
                self.rebuild_sidebar();
                self.relayout_views();
                self.update_window_title();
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

    fn focus_url_field(&self) {
        if let (Some(window), Some(controls)) = (
            self.ivars().window.get(),
            self.ivars().new_tab_controls.get(),
        ) {
            let _ = window.makeFirstResponder(Some(&controls.url_field));
        }
    }

    fn current_selected_account_id(&self) -> Option<Uuid> {
        let guard = self.ivars().context.borrow();
        guard.as_ref().and_then(|ctx| ctx.hub.selected_account_id())
    }

    fn rebuild_sidebar(&self) {
        let mtm = MainThreadMarker::from(self);
        let Some(sidebar) = self.ivars().sidebar_controls.get() else {
            return;
        };

        let (groups, total_active) = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            let groups = ctx.hub.sidebar_groups().unwrap_or_default();
            let active = groups.iter().map(|g| g.active_count).sum::<usize>();
            (groups, active)
        };

        let subtitle_text = match total_active {
            0 => "Nenhuma sessão ativa".to_string(),
            1 => "1 sessão ativa".to_string(),
            n => format!("{n} sessões ativas"),
        };
        sidebar
            .subtitle_label
            .setStringValue(&NSString::from_str(&subtitle_text));

        let mut account_ids = Vec::new();
        let mut group_ids = Vec::new();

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
            let active_view_account = match self.ivars().main_view_mode.get() {
                MainViewMode::Game(id) => Some(id),
                MainViewMode::NewTab => None,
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
                    let row_h = 32.0;
                    let fill = if is_selected {
                        NSColor::controlAccentColor().colorWithAlphaComponent(0.18)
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
                    }

                    let row_w = inner_w - 4.0;
                    let btn_w = if account.is_active {
                        row_w - 30.0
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

                    if account.is_active {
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

        let bounds = main_area.bounds();
        game_container.setFrame(bounds);
        new_tab.overlay.setFrame(bounds);

        let card_x = ((bounds.size.width - NEW_TAB_CARD_WIDTH) * 0.5).max(20.0);
        let card_y = ((bounds.size.height - NEW_TAB_CARD_HEIGHT) * 0.5).max(20.0);
        new_tab.card.setFrame(NSRect::new(
            NSPoint::new(card_x, card_y),
            NSSize::new(NEW_TAB_CARD_WIDTH, NEW_TAB_CARD_HEIGHT),
        ));

        let force_hidden = self.ivars().window_state.get() == WindowState::Hidden;
        let webviews = self.ivars().webviews.borrow();
        let has_active_game = !webviews.is_empty();
        new_tab.cancel_button.setHidden(!has_active_game);

        match self.ivars().main_view_mode.get() {
            MainViewMode::Game(selected_id) => {
                new_tab.overlay.setHidden(true);
                game_container.setHidden(false);
                for (id, entry) in webviews.iter() {
                    entry.webview.setFrame(game_container.bounds());
                    entry.webview.setHidden(force_hidden || *id != selected_id);
                }
            }
            MainViewMode::NewTab => {
                new_tab.overlay.setHidden(false);
                game_container.setHidden(true);
                for entry in webviews.values() {
                    entry.webview.setHidden(true);
                }
            }
        }
    }

    fn update_window_title(&self) {
        let Some(window) = self.ivars().window.get() else {
            return;
        };
        let title = match self.ivars().main_view_mode.get() {
            MainViewMode::NewTab => "Idle Hub — Nova aba".to_string(),
            MainViewMode::Game(selected_id) => {
                let guard = self.ivars().context.borrow();
                guard
                    .as_ref()
                    .and_then(|ctx| {
                        let groups = ctx.hub.sidebar_groups().ok()?;
                        for g in groups {
                            if let Some(acc) = g.accounts.into_iter().find(|a| a.id == selected_id)
                            {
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
                // Diretriz #260: ocultar explicitamente todas as WKWebViews antes de orderOut.
                for entry in self.ivars().webviews.borrow().values() {
                    entry.webview.setHidden(true);
                }
                window.orderOut(None);
                self.ivars().window_state.set(state);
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
                // Exercita exatamente os campos nativos NSTextField do painel Nova Aba.
                if self.ivars().main_view_mode.get() != MainViewMode::NewTab {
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
        let (config, groups, selected_id) = {
            let guard = self.ivars().context.borrow();
            let ctx = guard.as_ref().expect("RuntimeContext indisponível");
            (
                ctx.config.clone(),
                ctx.hub.sidebar_groups().unwrap_or_default(),
                ctx.hub.selected_account_id(),
            )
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

        json!({
            "pid": std::process::id(),
            "db_path": config.db_path.display().to_string(),
            "scheduling_policy": config.scheduling_policy.as_str(),
            "prevent_app_nap": config.prevent_app_nap,
            "activity_assertion_active": self.ivars().activity_token.borrow().is_some(),
            "window_state": self.ivars().window_state.get().as_str(),
            "window_visible": window_visible,
            "window_miniaturized": window_miniaturized,
            "main_view_mode": self.ivars().main_view_mode.get().as_str(),
            "selected_account_id": selected_id.map(|id| id.to_string()),
            "active_webviews_count": webviews.len(),
            "visible_webview_account_ids": main_area_visible_webviews,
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
            let (has_webview, webview_hidden, web_pid, current_url, webview_uuid) = match wv {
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
                        Some(entry.webview.isHidden()),
                        web_pid,
                        loaded_url.unwrap_or_else(|| entry.url.clone()),
                        Some(entry.data_store_uuid.to_string()),
                    )
                }
                None => (false, None, 0, acc.url.clone(), None),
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
                "webview_hidden": webview_hidden,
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

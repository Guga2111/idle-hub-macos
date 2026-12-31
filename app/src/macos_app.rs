use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{define_class, msg_send, sel, AllocAnyThread, ClassType, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSApplication,
    NSApplicationActivationPolicy, NSApplicationDelegate, NSAutoresizingMaskOptions,
    NSBackingStoreType, NSBorderType, NSBox, NSBoxType, NSButton, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSEvent, NSEventModifierFlags, NSEventType, NSFont, NSLineBreakMode,
    NSMenu, NSMenuItem, NSPasteboard, NSPasteboardTypeString, NSScrollView, NSSecureTextField,
    NSStatusBar, NSStatusItem, NSTextAlignment, NSTextField, NSTitlePosition,
    NSVariableStatusItemLength, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification, NSWorkspaceDidWakeNotification,
};
use objc2_foundation::{
    ns_string, MainThreadMarker, NSActivityOptions, NSArray, NSData, NSDate, NSDictionary, NSError,
    NSHTTPCookie, NSHTTPCookieDomain, NSHTTPCookieExpires, NSHTTPCookieName, NSHTTPCookiePath,
    NSHTTPCookieSecure, NSHTTPCookieValue, NSHTTPURLResponse, NSInteger, NSNotification, NSObject,
    NSObjectProtocol, NSPoint, NSProcessInfo, NSRect, NSSize, NSString, NSTimer,
    NSURLAuthenticationChallenge, NSURLCredential, NSURLRequest,
    NSURLSessionAuthChallengeDisposition, NSURL, NSUUID,
};
use objc2_local_authentication::{LAContext, LAError, LAPolicy};
use objc2_web_kit::{
    WKContentWorld, WKInactiveSchedulingPolicy, WKNavigation, WKNavigationAction,
    WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationResponse,
    WKNavigationResponsePolicy, WKNavigationType, WKScriptMessage, WKScriptMessageHandler,
    WKUIDelegate, WKUserContentController, WKUserScript, WKUserScriptInjectionTime, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore, WKWindowFeatures,
};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::catalog::{
    format_elapsed_since, CatalogCardActions, CatalogFetch, CatalogFreshness, CompatibilityStatus,
};
use crate::config::{AppConfig, SchedulingPolicy, WindowState};
use crate::control::{ControlCommand, ControlEnvelope, ControlResponse, ControlServer};
use crate::device_link::{
    execute_callback_exchange, ActivationManager, ActivationState, CallbackHttpReply,
    LoopbackCallbackListener, PendingLinkAttempt, PreparedLinkStart,
};
use crate::game_modules::pokeafk::bridge::{
    build_set_diagnostic_js, POKEAFK_MESSAGE_HANDLER_NAME, POKEAFK_OBSERVER_JS,
};
use crate::game_modules::{module_for_group_key, GameModuleId};
use crate::hub::{HubManager, SelectOutcome};
use crate::hub_client::{
    DeviceStatusOutcome, HubApiClient, HubApiError, NsUrlSessionHubClient, StartDeviceLinkRequest,
    StartDeviceLinkResponse,
};
use crate::keychain::{
    DeviceCredentialStore, MacOsGameLoginStore, MacOsKeychainStore, StoredDeviceCredential,
};
use crate::layout::{
    compute_grid_tile_rects, compute_webview_visibility, select_grid_account_ids, RectF,
    LIVE_PANEL_MIN_WIDTH, MAX_GRID_TILES,
};
use crate::live_channel::{
    is_allowed_panel_navigation, parse_live_channel_link, LiveChannel, LiveService,
};
use crate::login_vault::{GameLoginDraft, LocalAuthGrant, LoginVault, LoginVaultError};
use crate::model::{
    AccountProfile, AttentionKind, GameGroupView, NewTabPrefill, SessionEventKind,
    SessionHealthState, SidebarMode, SidebarState, ViewMode, MAX_CONCURRENT_SESSIONS_PER_GAME,
};
use crate::notifications::{
    MacOsNotificationCenter, NotificationKind, NotificationRequest, NotificationSink,
};
use crate::recovery::{
    classify_wk_navigation_error, detect_login_required, format_backoff_duration,
    is_recoverable_http_status, FailureKind, LoginRequiredReason, NavigationErrorClass,
    PageAuthSnapshot, RecoveryAction, RecoveryConfig, RecoveryManager, WakeProbeResult,
};
use crate::settings::{
    step_zoom_percent, zoom_factor, AppSettings, AudioMuteMode, DEFAULT_ZOOM_PERCENT,
    ZOOM_STEP_PERCENT,
};
use crate::sync::{
    build_replay_event_js, build_set_role_js, parse_bridge_message, validate_and_normalize_event,
    InputSyncState, SyncBridgeMessage, SyncRole, SYNC_BRIDGE_JS, SYNC_MESSAGE_HANDLER_NAME,
};
use crate::topidle::{
    is_allowed_topidle_panel_navigation, validate_topidle_link, VoteStatus, TOPIDLE_RANKING_URL,
};
use crate::updater::{
    check_for_updates, detect_local_build_update, download_and_verify_update,
    install_local_app_and_relaunch, install_verified_dmg_and_relaunch, open_verified_dmg,
    UpdateCheckOutcome, UpdateInfo, CURRENT_APP_VERSION,
};
use crate::url_policy::{
    evaluate_game_navigation, is_download_response, secure_web_host, GameNavigationDecision,
};

#[path = "macos_app/account_extensions.rs"]
mod account_extensions;
#[path = "macos_app/grid.rs"]
mod grid;
#[path = "macos_app/hunt_monitor.rs"]
mod hunt_monitor;
#[path = "macos_app/live_queue.rs"]
mod live_queue;
#[path = "macos_app/panel_divider.rs"]
mod panel_divider;
#[path = "macos_app/pokeafk_engine.rs"]
mod pokeafk_engine;
#[path = "macos_app/pokeafk_hub.rs"]
mod pokeafk_hub;
#[path = "macos_app/popout.rs"]
mod popout;
#[path = "macos_app/settings_panel.rs"]
mod settings_panel;
#[path = "macos_app/sidebar.rs"]
mod sidebar;
#[path = "macos_app/tab_memory.rs"]
mod tab_memory;
#[path = "macos_app/theme.rs"]
mod theme;
use grid::{GridTileControls, TileInfo};
use panel_divider::PanelDivider;
use pokeafk_engine::PokeAfkEngineControls;
use pokeafk_hub::{PokeAfkHubControls, PokeAfkRuntimeState};
use popout::PopoutWindowEntry;
use settings_panel::{
    GameModuleSettingsEntry, SettingsControls, UpdateSheetControls, UpdateUiState,
};
use sidebar::{SidebarControls, SidebarRowRecord, TopBarControls};
use tab_memory::{webkit_process, MemoryUiState, WebKitProcess};

use theme::{
    ButtonStyle, Tone, Type, GRID_GAP, GRID_PADDING, GRID_TILE_BORDER_INSET,
    GRID_TILE_HEADER_HEIGHT,
};

// Medidas das telas, compostas das escalas de `theme` (a altura dos cartões é a soma da pilha
// de cada um: recuo `SPACE_6`, título, texto, campos `h-7`, aviso e botões).
const NEW_TAB_CARD_WIDTH: f64 = 540.0;
const NEW_TAB_CARD_HEIGHT: f64 = 404.0;
const ACTIVATION_CARD_WIDTH: f64 = 560.0;
const ACTIVATION_CARD_HEIGHT: f64 = 408.0;
const LOGIN_CARD_WIDTH: f64 = 540.0;
const LOGIN_CARD_HEIGHT: f64 = 476.0;
/// Aviso de duas linhas de texto (`py-2`).
const NOTICE_HEIGHT: f64 = 2.0 * theme::SPACE_4 + 2.0 * theme::SPACE_2;
/// Aviso do vínculo: até quatro linhas.
const ACTIVATION_STATUS_HEIGHT: f64 = 4.0 * theme::SPACE_4 + 2.0 * theme::SPACE_2;
/// Cabeçalho do Histórico e do Catálogo: `py-3`, título `xl` e resumo.
const SCREEN_HEADER_HEIGHT: f64 =
    2.0 * theme::SPACE_3 + theme::SPACE_6 + theme::SPACE_1 + theme::SPACE_4;
/// Espaço reservado aos botões à direita do cabeçalho das telas.
const SCREEN_HEADER_BUTTONS_WIDTH: f64 = 280.0;
/// Segundos até limpar a senha copiada, se a área de transferência não mudou nesse meio-tempo.
const COPIED_PASSWORD_CLEAR_SECS: u64 = 60;
/// Marca de conteúdo sensível respeitada por gerenciadores de área de transferência
/// (convenção nspasteboard.org): a senha copiada não entra no histórico deles.
const CONCEALED_PASTEBOARD_TYPE: &str = "org.nspasteboard.ConcealedType";
/// Cabeçalho do painel lateral: três linhas de controles `h-7` e o estado em duas linhas.
const LIVE_PANEL_HEADER_HEIGHT: f64 = theme::SPACE_3
    + 3.0 * (theme::CONTROL_HEIGHT + theme::SPACE_2)
    + 2.0 * theme::SPACE_4
    + theme::SPACE_2;
const LIVE_PANEL_TITLE: &str = "Lives · Twitch e Kick";
const LIVE_PANEL_IDLE_MESSAGE: &str =
    "Cole o link de um canal e clique em Abrir canal (com chat) ou Assistir (só o player). Nada toca antes disso.";
const SIGKILL_NUM: i32 = 9;

#[link(name = "System", kind = "dylib")]
extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
    fn kill(pid: i32, sig: i32) -> i32;
}

thread_local! {
    static ACTIVE_DELEGATE: RefCell<Option<Retained<AppDelegate>>> = const { RefCell::new(None) };
}

extern "C" fn drain_commands_on_main(_ctx: *mut c_void) {
    ACTIVE_DELEGATE.with(|slot| {
        if let Some(delegate) = slot.borrow().as_ref() {
            delegate.drain_control_commands();
            delegate.drain_link_events();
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

/// Painel que cobre a área do jogo (no máximo um por vez).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MainOverlay {
    None,
    NewTab,
    History,
    Catalog,
    /// Cofre de login de uma conta de jogo.
    Login,
    /// Tela dedicada de Ajustes (`⌘,`).
    Settings,
    /// Central pokeAFK em modo tela cheia.
    PokeAfk,
}

impl MainOverlay {
    /// Painéis de consulta que podem ficar abertos sem nenhuma sessão ativa.
    fn is_info_panel(self) -> bool {
        matches!(
            self,
            Self::History | Self::Catalog | Self::Login | Self::Settings | Self::PokeAfk
        )
    }
}

/// Modo do painel lateral redimensionável à direita da área de jogos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SidePanelMode {
    Closed,
    Live,
    PokeAfk,
}

struct ActiveWebView {
    instance_id: u64,
    account_id: Uuid,
    data_store_uuid: Uuid,
    url: String,
    data_store: Retained<WKWebsiteDataStore>,
    user_content_controller: Retained<WKUserContentController>,
    _script_message_handler: Retained<GameScriptMessageHandler>,
    registered_script_handlers: Vec<&'static str>,
    webview: Retained<WKWebView>,
}

/// Controles do painel lateral (à direita da área dos jogos): lives e páginas do TopIdle.
struct LivePanelControls {
    divider: Retained<PanelDivider>,
    panel: Retained<SidePanelView>,
    title_label: Retained<NSTextField>,
    url_field: Retained<NSTextField>,
    channel_button: Retained<NSButton>,
    play_button: Retained<NSButton>,
    browser_button: Retained<theme::Button>,
    close_button: Retained<NSButton>,
    status_label: Retained<NSTextField>,
    body: Retained<NSView>,
    placeholder_label: Retained<NSTextField>,
}

/// O que o painel mostra de um canal ao vivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiveView {
    /// Página oficial completa, com o chat: a ação principal (**Abrir canal**).
    Page,
    /// Só o player (**Assistir**).
    Player,
}

/// Página exibida no painel lateral.
enum PanelPage {
    /// Página oficial completa do canal, com o chat (**Abrir canal**).
    LivePage(LiveChannel),
    /// Só o player do canal (**Assistir**).
    LivePlayer(LiveChannel),
    /// Página pública do TopIdle (votação de um jogo ou ranking mensal). `url` já
    /// passou por [`validate_topidle_link`]: HTTPS, host oficial, sem dado de conta.
    /// Quando `account_id` é `Some`, usa um `WKWebsiteDataStore` isolado dessa conta.
    TopIdle {
        url: String,
        title: String,
        account_id: Option<Uuid>,
    },
}

impl PanelPage {
    fn live_channel(&self) -> Option<&LiveChannel> {
        match self {
            Self::LivePage(channel) | Self::LivePlayer(channel) => Some(channel),
            Self::TopIdle { .. } => None,
        }
    }

    fn site(&self) -> PanelSite {
        match self.live_channel() {
            Some(channel) => PanelSite::Live(channel.service()),
            None => PanelSite::TopIdle,
        }
    }

    fn label(&self) -> String {
        match self {
            Self::LivePage(channel) | Self::LivePlayer(channel) => channel.label(),
            Self::TopIdle { title, .. } => format!("TopIdle · {title}"),
        }
    }

    /// Endereço carregado no painel, sempre construído do canal validado ou do
    /// link validado do TopIdle.
    fn load_url(&self) -> String {
        match self {
            Self::LivePage(channel) => channel.page_url(),
            Self::LivePlayer(channel) => channel.player_url(),
            Self::TopIdle { url, .. } => url.clone(),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::LivePage(_) => "live_page",
            Self::LivePlayer(_) => "live_player",
            Self::TopIdle { .. } => "topidle",
        }
    }
}

/// Política de navegação do painel para o site carregado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PanelSite {
    Live(LiveService),
    TopIdle,
}

impl PanelSite {
    /// Se o quadro principal (ou uma janela de login) do painel pode abrir `url`.
    fn allows(self, url: &str) -> bool {
        match self {
            Self::Live(service) => is_allowed_panel_navigation(service, url),
            // O login do Google abre a janela vazia e só depois a leva ao endereço dele; essa
            // segunda navegação passa por aqui de novo.
            Self::TopIdle => {
                matches!(url, "" | "about:blank") || is_allowed_topidle_panel_navigation(url)
            }
        }
    }

    /// O que o painel abre com este site, para a mensagem de navegação bloqueada.
    fn allowed_pages(self) -> String {
        match self {
            Self::Live(service) => format!("páginas oficiais da {}", service.display_name()),
            Self::TopIdle => "o TopIdle e o login dele (Discord e Google)".to_string(),
        }
    }
}

/// WebView do painel lateral.
///
/// Fica fora de `webviews` de propósito: não entra nos comandos de controle, na
/// recuperação nem na visibilidade das sessões de jogo. Usa o perfil persistente
/// do painel ([`HubManager::web_panel_data_store_uuid`]), separado dos perfis de
/// jogo, sem scripts nem handlers do hub.
struct PanelSession {
    page: PanelPage,
    webview: Retained<WKWebView>,
    /// Janela de login aberta pela página (por exemplo, a do Google), sobre a página.
    popup: Option<Retained<WKWebView>>,
    load_failed: bool,
    navigation_delegate: Retained<PanelNavigationDelegate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiveStatusTone {
    Info,
    Error,
}

struct ScheduledRetryTimer {
    _token: u64,
    timer: Retained<NSTimer>,
}

struct HistoryControls {
    overlay: Retained<NSView>,
    header_bar: Retained<NSView>,
    summary_label: Retained<NSTextField>,
    reevaluate_button: Retained<NSButton>,
    close_button: Retained<NSButton>,
    notification_banner: Retained<NSBox>,
    notification_label: Retained<NSTextField>,
    scroll_view: Retained<NSScrollView>,
}

struct CatalogControls {
    overlay: Retained<NSView>,
    header_bar: Retained<NSView>,
    summary_label: Retained<NSTextField>,
    refresh_button: Retained<NSButton>,
    close_button: Retained<NSButton>,
    scroll_view: Retained<NSScrollView>,
}

struct LoginControls {
    overlay: Retained<NSView>,
    card: Retained<NSBox>,
    subtitle_label: Retained<NSTextField>,
    username_field: Retained<NSTextField>,
    password_field: Retained<NSSecureTextField>,
    /// Senha em texto só depois da autenticação local; vazio e oculto no resto do tempo.
    revealed_label: Retained<NSTextField>,
    note_field: Retained<NSTextField>,
    feedback_box: Retained<NSBox>,
    feedback_label: Retained<NSTextField>,
    reveal_button: Retained<NSButton>,
    copy_button: Retained<NSButton>,
    delete_button: Retained<NSButton>,
    close_button: Retained<NSButton>,
    save_button: Retained<NSButton>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoginSecretAction {
    Reveal,
    Copy,
}

impl LoginSecretAction {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "reveal" => Ok(Self::Reveal),
            "copy" => Ok(Self::Copy),
            other => Err(format!("ação inválida '{other}'; use reveal ou copy")),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Reveal => "reveal",
            Self::Copy => "copy",
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Self::Reveal => "revelar",
            Self::Copy => "copiar",
        }
    }

    /// Motivo exibido no diálogo do macOS ("Idle Hub" está tentando ...).
    fn auth_reason(self, account_name: &str) -> String {
        format!("{} a senha salva da conta “{account_name}”", self.verb())
    }
}

/// Autenticação local em andamento; o `LAContext` precisa viver até a resposta.
struct PendingLoginAuth {
    request_id: u64,
    account_id: Uuid,
    action: LoginSecretAction,
    context: Retained<LAContext>,
}

#[derive(Debug)]
struct LoginAuthFailure {
    cancelled: bool,
    message: String,
}

impl LoginAuthFailure {
    fn from_ns_error(error: Option<&NSError>) -> Self {
        match error {
            Some(error) => {
                let code = error.code();
                Self {
                    cancelled: [
                        LAError::UserCancel.0,
                        LAError::SystemCancel.0,
                        LAError::AppCancel.0,
                    ]
                    .contains(&code),
                    message: error.localizedDescription().to_string(),
                }
            }
            None => Self {
                cancelled: false,
                message: "falha desconhecida".to_string(),
            },
        }
    }
}

/// Mensagem exibida no painel do cofre. Nunca contém usuário, senha ou nota.
struct LoginFeedback {
    message: String,
    is_error: bool,
}

impl LoginFeedback {
    fn info(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            is_error: false,
        }
    }

    fn error(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            is_error: true,
        }
    }
}

/// Onde um link do TopIdle ou um canal ao vivo abre: no painel lateral (clique)
/// ou no navegador padrão (⌘+clique e **Abrir no navegador**).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PanelTarget {
    Panel,
    Browser,
}

impl PanelTarget {
    fn from_in_browser(in_browser: bool) -> Self {
        if in_browser {
            Self::Browser
        } else {
            Self::Panel
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Panel => "panel",
            Self::Browser => "browser",
        }
    }
}

struct OpenedTopIdleLink {
    url: String,
    target: PanelTarget,
    default_browser_app_path: Option<String>,
}

/// Estado da atualização do catálogo nesta execução do app.
#[derive(Default)]
struct CatalogUiState {
    refreshing: bool,
    /// Resultado da última tentativa; `None` antes da primeira resposta.
    freshness: Option<CatalogFreshness>,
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

enum LinkUiEvent {
    LinkStarted {
        attempt_id: u64,
        prepared: PreparedLinkStart,
        result: Result<StartDeviceLinkResponse, HubApiError>,
        reply_tx: Option<mpsc::Sender<ControlResponse>>,
    },
    CallbackCompleted {
        attempt_id: u64,
        result: Result<StoredDeviceCredential, String>,
    },
    VerificationCompleted {
        credential: StoredDeviceCredential,
        outcome: Result<DeviceStatusOutcome, HubApiError>,
        reply_tx: Option<mpsc::Sender<ControlResponse>>,
    },
    UnlinkCompleted {
        result: Result<(), String>,
        reply_tx: Option<mpsc::Sender<ControlResponse>>,
    },
    CatalogFetched {
        result: Result<CatalogFetch, HubApiError>,
    },
    LoginAuthCompleted {
        request_id: u64,
        result: Result<(), LoginAuthFailure>,
    },
    ClearCopiedPassword {
        change_count: NSInteger,
    },
    FocusAccountFromNotification {
        account_id: Uuid,
    },
    UpdateChecked {
        result: Result<UpdateCheckOutcome, String>,
        manual: bool,
    },
    UpdateDownloadProgress {
        downloaded: u64,
        total: Option<u64>,
    },
    UpdateDownloadFinished {
        result: Result<std::path::PathBuf, String>,
    },
    LiveStatusChecked {
        results: Vec<(String, Option<bool>)>,
    },
}

struct ActivationControls {
    overlay: Retained<NSView>,
    card: Retained<NSBox>,
    heading_label: Retained<NSTextField>,
    subtitle_label: Retained<NSTextField>,
    hub_url_field: Retained<NSTextField>,
    device_name_field: Retained<NSTextField>,
    status_box: Retained<NSBox>,
    status_label: Retained<NSTextField>,
    link_button: Retained<NSButton>,
    cancel_button: Retained<NSButton>,
}

struct MenuControls {
    focus_view_item: Retained<NSMenuItem>,
    grid_view_item: Retained<NSMenuItem>,
    history_item: Retained<NSMenuItem>,
    catalog_item: Retained<NSMenuItem>,
    live_item: Retained<NSMenuItem>,
    pokeafk_item: Retained<NSMenuItem>,
    hunt_monitor_item: Retained<NSMenuItem>,
    settings_item: Retained<NSMenuItem>,
    sync_controls_item: Retained<NSMenuItem>,
    sidebar_toggle_item: Retained<NSMenuItem>,
    sidebar_compact_item: Retained<NSMenuItem>,
    account_slot_items: Vec<Retained<NSMenuItem>>,
}

struct RuntimeContext {
    config: AppConfig,
    hub: HubManager,
    login_vault: LoginVault,
    command_rx: mpsc::Receiver<ControlEnvelope>,
    link_event_tx: mpsc::Sender<LinkUiEvent>,
    link_event_rx: mpsc::Receiver<LinkUiEvent>,
    _control_server: Option<ControlServer>,
}

struct GameScriptMessageHandlerIvars {
    owner: Weak<AppDelegate>,
    account_id: Uuid,
}

fn script_message_body_to_string(body: &AnyObject) -> String {
    if let Some(s) = body.downcast_ref::<NSString>() {
        return s.to_string();
    }
    let desc: Retained<NSString> = unsafe { msg_send![body, description] };
    desc.to_string()
}

define_class!(
    /// Ponte reutilizável `WKScriptMessageHandler` anexada ao `WKUserContentController` de cada
    /// `WKWebView` de jogo (Fase 2: `idleHubSync`; Fase 3: `idleHubPokeAfk`).
    ///
    /// Mantém apenas `Weak<AppDelegate>` para evitar ciclos de retenção. Os nomes registrados em
    /// `ActiveWebView::registered_script_handlers` são removidos via
    /// `removeScriptMessageHandlerForName:` durante o teardown da `WKWebView`.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = GameScriptMessageHandlerIvars]
    struct GameScriptMessageHandler;

    unsafe impl NSObjectProtocol for GameScriptMessageHandler {}

    unsafe impl WKScriptMessageHandler for GameScriptMessageHandler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn user_content_controller_did_receive_script_message(
            &self,
            _user_content_controller: &WKUserContentController,
            message: &WKScriptMessage,
        ) {
            let name = unsafe { message.name() }.to_string();
            let body = unsafe { message.body() };
            let raw_body = script_message_body_to_string(&body);
            if let Some(owner) = self.ivars().owner.load() {
                owner.handle_game_script_message(self.ivars().account_id, &name, &raw_body);
            }
        }
    }
);

impl GameScriptMessageHandler {
    fn new(mtm: MainThreadMarker, owner: &AppDelegate, account_id: Uuid) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(GameScriptMessageHandlerIvars {
            owner: Weak::new(owner),
            account_id,
        });
        unsafe { msg_send![super(this), init] }
    }
}

struct PanelNavigationDelegateIvars {
    owner: Weak<AppDelegate>,
    site: PanelSite,
}

fn navigation_action_url(navigation_action: &WKNavigationAction) -> String {
    let request = unsafe { navigation_action.request() };
    request
        .URL()
        .and_then(|url| url.absoluteString())
        .map(|url| url.to_string())
        .unwrap_or_default()
}

define_class!(
    /// Delegate de navegação e de janelas da WebView do painel lateral.
    ///
    /// Restringe o quadro principal e as janelas de login ao site carregado
    /// ([`PanelSite::allows`]); links do usuário para outros hosts vão para o
    /// navegador padrão. Informa falhas ao hub para oferecer **Abrir no navegador**.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = PanelNavigationDelegateIvars]
    struct PanelNavigationDelegate;

    unsafe impl NSObjectProtocol for PanelNavigationDelegate {}

    unsafe impl WKNavigationDelegate for PanelNavigationDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn web_view_decide_policy_for_navigation_action(
            &self,
            _web_view: &WKWebView,
            navigation_action: &WKNavigationAction,
            decision_handler: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // Subquadros (players, botões de login e anúncios incorporados) seguem a
            // política de origem do WebKit; o quadro principal e pedidos de nova janela
            // (`target=_blank`, sem quadro de destino) ficam no site do painel.
            let target_frame = unsafe { navigation_action.targetFrame() };
            let targets_subframe = target_frame
                .as_ref()
                .is_some_and(|frame| unsafe { !frame.isMainFrame() });
            let url = navigation_action_url(navigation_action);
            let allowed = targets_subframe || self.ivars().site.allows(&url);
            decision_handler.call((if allowed {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            },));
            if !allowed {
                // Clique em link (ou `target=_blank`) é gesto do usuário: segue no
                // navegador padrão. Redirecionamentos e scripts só são bloqueados.
                let user_link = target_frame.is_none()
                    || unsafe { navigation_action.navigationType() }
                        == WKNavigationType::LinkActivated;
                if let Some(owner) = self.ivars().owner.load() {
                    owner.handle_panel_navigation_blocked(self.ivars().site, &url, user_link);
                }
            }
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn web_view_decide_policy_for_navigation_response(
            &self,
            web_view: &WKWebView,
            navigation_response: &WKNavigationResponse,
            decision_handler: &block2::DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            let mut http_error = None;
            if unsafe { navigation_response.isForMainFrame() } {
                let response = unsafe { navigation_response.response() };
                let is_http: bool =
                    unsafe { msg_send![&*response, isKindOfClass: NSHTTPURLResponse::class()] };
                if is_http {
                    let status_code: NSInteger = unsafe { msg_send![&*response, statusCode] };
                    if status_code >= 400 {
                        http_error = Some(status_code);
                    }
                }
            }
            decision_handler.call((WKNavigationResponsePolicy::Allow,));
            if let (Some(code), Some(owner)) = (http_error, self.ivars().owner.load()) {
                owner
                    .handle_panel_load_failed(web_view, format!("o serviço respondeu HTTP {code}"));
            }
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn web_view_did_finish_navigation(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
        ) {
            if let Some(owner) = self.ivars().owner.load() {
                owner.handle_panel_did_finish(web_view);
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn web_view_did_fail_provisional_navigation(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            self.report_navigation_error(web_view, error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn web_view_did_fail_navigation(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            self.report_navigation_error(web_view, error);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn web_view_web_content_process_did_terminate(&self, web_view: &WKWebView) {
            if let Some(owner) = self.ivars().owner.load() {
                owner.handle_panel_load_failed(
                    web_view,
                    "o processo do WebKit do painel foi encerrado".to_string(),
                );
            }
        }
    }

    unsafe impl WKUIDelegate for PanelNavigationDelegate {
        /// `window.open` e `target=_blank`: janelas do próprio site (login do Google,
        /// por exemplo) abrem sobre a página no painel, com a configuração recebida,
        /// como o WebKit exige para manter `window.opener`; as demais vão para o
        /// navegador padrão.
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn web_view_create_web_view(
            &self,
            _web_view: &WKWebView,
            configuration: &WKWebViewConfiguration,
            navigation_action: &WKNavigationAction,
            _window_features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            let url = navigation_action_url(navigation_action);
            self.ivars()
                .owner
                .load()
                .and_then(|owner| owner.open_panel_popup(self.ivars().site, configuration, &url))
        }

        #[unsafe(method(webViewDidClose:))]
        fn web_view_did_close(&self, web_view: &WKWebView) {
            if let Some(owner) = self.ivars().owner.load() {
                owner.close_panel_popup(web_view);
            }
        }
    }
);

impl PanelNavigationDelegate {
    fn new(mtm: MainThreadMarker, owner: &AppDelegate, site: PanelSite) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PanelNavigationDelegateIvars {
            owner: Weak::new(owner),
            site,
        });
        unsafe { msg_send![super(this), init] }
    }

    fn report_navigation_error(&self, web_view: &WKWebView, error: &NSError) {
        let domain = error.domain().to_string();
        let code = error.code() as i64;
        let description = error.localizedDescription().to_string();
        if let NavigationErrorClass::Recoverable(summary) =
            classify_wk_navigation_error(&domain, code, &description)
        {
            if let Some(owner) = self.ivars().owner.load() {
                owner.handle_panel_load_failed(web_view, summary);
            }
        }
    }
}

define_class!(
    /// Janela principal e de pop-out do Idle Hub: absorve `keyDown:` / `noResponderFor:`
    /// não tratados (ex.: WASD e setas seguradas em jogos WebKit) sem disparar `NSBeep()`.
    /// Atalhos com `⌘` continuam passando normalmente por `performKeyEquivalent:` e pelo menu.
    #[unsafe(super = NSWindow)]
    #[thread_kind = MainThreadOnly]
    pub(super) struct HubWindow;

    impl HubWindow {
        #[unsafe(method(keyDown:))]
        fn key_down(&self, _event: &NSEvent) {
            // Não encaminhar para super (NSWindow::keyDown chama NSBeep()).
        }

        #[unsafe(method(noResponderFor:))]
        fn no_responder_for(&self, event_selector: objc2::runtime::Sel) {
            if event_selector == sel!(keyDown:) || event_selector == sel!(noop:) {
                return;
            }
            unsafe {
                let _: () = msg_send![super(self), noResponderFor: event_selector];
            }
        }
    }
);

impl HubWindow {
    pub(super) fn create(
        mtm: MainThreadMarker,
        content_rect: NSRect,
        style_mask: NSWindowStyleMask,
        backing: NSBackingStoreType,
        defer: bool,
    ) -> Retained<NSWindow> {
        let this = Self::alloc(mtm).set_ivars(());
        let window: Retained<Self> = unsafe {
            msg_send![
                super(this),
                initWithContentRect: content_rect,
                styleMask: style_mask,
                backing: backing,
                defer: defer
            ]
        };
        Retained::into_super(window)
    }
}

define_class!(
    /// Contêiner das `WKWebView`s de jogo: impede que `keyDown:` não consumidos pela página
    /// (como WASD e setas em jogos canvas) subam até a janela disparando `NSBeep()`.
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    pub(super) struct GameKeyAbsorbingView;

    impl GameKeyAbsorbingView {
        #[unsafe(method(keyDown:))]
        fn key_down(&self, _event: &NSEvent) {
            // Absorve silenciosamente teclas de jogo que a página não marcou com preventDefault().
        }

        #[unsafe(method(noResponderFor:))]
        fn no_responder_for(&self, event_selector: objc2::runtime::Sel) {
            if event_selector == sel!(keyDown:) || event_selector == sel!(noop:) {
                return;
            }
            unsafe {
                let _: () = msg_send![super(self), noResponderFor: event_selector];
            }
        }
    }
);

impl GameKeyAbsorbingView {
    pub(super) fn new_with_frame(mtm: MainThreadMarker, frame: NSRect) -> Retained<NSView> {
        let this = Self::alloc(mtm).set_ivars(());
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        Retained::into_super(view)
    }
}

define_class!(
    /// `WKWebView` de jogo: mantém edição nativa em inputs/chat intacta, mas suprime
    /// `doCommandBySelector:(noop:)` e `noResponderFor:(keyDown:)` que causam o beep do macOS
    /// ao andar com WASD ou setas em jogos sem campo de texto focado.
    #[unsafe(super = WKWebView)]
    #[thread_kind = MainThreadOnly]
    struct GameWebView;

    impl GameWebView {
        #[unsafe(method(doCommandBySelector:))]
        fn do_command_by_selector(&self, selector: objc2::runtime::Sel) {
            if selector == sel!(noop:) {
                return;
            }
            unsafe {
                let _: () = msg_send![super(self), doCommandBySelector: selector];
            }
        }

        #[unsafe(method(noResponderFor:))]
        fn no_responder_for(&self, event_selector: objc2::runtime::Sel) {
            if event_selector == sel!(keyDown:) || event_selector == sel!(noop:) {
                return;
            }
            unsafe {
                let _: () = msg_send![super(self), noResponderFor: event_selector];
            }
        }
    }
);

impl GameWebView {
    fn create(
        mtm: MainThreadMarker,
        frame: NSRect,
        configuration: &WKWebViewConfiguration,
    ) -> Retained<WKWebView> {
        let this = Self::alloc(mtm).set_ivars(());
        let view: Retained<Self> =
            unsafe { msg_send![super(this), initWithFrame: frame, configuration: configuration] };
        Retained::into_super(view)
    }
}

define_class!(
    /// Contêiner do painel lateral: **Esc** com o foco nos controles nativos do
    /// painel (campo, botões) fecha a janela de login sobreposta ou o painel, como o
    /// botão **Fechar**. Com o foco na página, o Esc é da página
    /// (diálogos do TopIdle, player), e nada muda para os jogos.
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    struct SidePanelView;

    impl SidePanelView {
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            let is_plain_esc = event.r#type() == NSEventType::KeyDown
                && event.keyCode() == 53
                && (event.modifierFlags() & NSEventModifierFlags::DeviceIndependentFlagsMask)
                    .is_empty();
            if is_plain_esc && !self.isHiddenOrHasHiddenAncestor() && self.focus_in_native_controls() {
                let mtm = MainThreadMarker::from(self);
                unsafe {
                    NSApplication::sharedApplication(mtm).sendAction_to_from(
                        sel!(closeWebPanel:),
                        None,
                        Some(self),
                    )
                }
            } else {
                unsafe { msg_send![super(self), performKeyEquivalent: event] }
            }
        }
    }
);

impl SidePanelView {
    fn new_with_frame(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    /// O first responder (ou o campo dono do editor de texto ativo) é um controle
    /// nativo do painel, fora de qualquer `WKWebView`.
    fn focus_in_native_controls(&self) -> bool {
        let Some(responder) = self.window().and_then(|window| window.firstResponder()) else {
            return false;
        };
        let mut view: Option<Retained<NSView>> = responder.downcast::<NSView>().ok();
        if let Some(editor) = view.as_ref() {
            let responds: bool =
                unsafe { msg_send![&**editor, respondsToSelector: sel!(delegate)] };
            if responds {
                let delegate: Option<Retained<AnyObject>> =
                    unsafe { msg_send![&**editor, delegate] };
                if let Some(field) = delegate.and_then(|d| d.downcast::<NSView>().ok()) {
                    view = Some(field);
                }
            }
        }
        let Some(view) = view else {
            return false;
        };
        if !view.isDescendantOf(self) {
            return false;
        }
        let mut current = Some(view);
        while let Some(v) = current {
            if v.isKindOfClass(WKWebView::class()) {
                return false;
            }
            current = unsafe { v.superview() };
        }
        true
    }
}

struct AppDelegateIvars {
    context: RefCell<Option<RuntimeContext>>,
    activation: RefCell<ActivationManager>,
    skip_activation: Cell<bool>,
    link_listener: RefCell<Option<LoopbackCallbackListener>>,
    active_callback_attempt: Arc<Mutex<Option<(u64, PendingLinkAttempt)>>>,
    next_link_attempt_id: Cell<u64>,
    recovery: RefCell<RecoveryManager>,
    notifier: RefCell<Option<MacOsNotificationCenter>>,
    retry_timers: RefCell<HashMap<Uuid, ScheduledRetryTimer>>,
    window: OnceCell<Retained<NSWindow>>,
    sidebar_controls: OnceCell<SidebarControls>,
    top_bar_controls: OnceCell<TopBarControls>,
    /// Linhas desenhadas na barra lateral (status, clique e foco por nome).
    sidebar_rows: RefCell<Vec<SidebarRowRecord>>,
    /// Grupos com as contas recolhidas pelo chevron.
    collapsed_groups: RefCell<HashSet<Uuid>>,
    /// Contas do seletor da barra superior, na ordem dos itens.
    picker_account_ids: RefCell<Vec<Uuid>>,
    main_area: OnceCell<Retained<NSView>>,
    game_container: OnceCell<Retained<NSView>>,
    grid_backdrop: OnceCell<Retained<NSBox>>,
    grid_tiles: OnceCell<Vec<GridTileControls>>,
    new_tab_controls: OnceCell<NewTabControls>,
    history_controls: OnceCell<HistoryControls>,
    catalog_controls: OnceCell<CatalogControls>,
    login_controls: OnceCell<LoginControls>,
    settings_controls: OnceCell<SettingsControls>,
    settings_logout_account_ids: RefCell<Vec<Uuid>>,
    extra_game_module_entries: RefCell<Vec<GameModuleSettingsEntry>>,
    input_sync: RefCell<InputSyncState>,
    update_state: RefCell<UpdateUiState>,
    update_sheet: OnceCell<UpdateSheetControls>,
    popout_windows: RefCell<HashMap<Uuid, PopoutWindowEntry>>,
    popout_action_account_ids: RefCell<Vec<Uuid>>,
    heartbeat_timer: RefCell<Option<Retained<NSTimer>>>,
    last_heartbeat_ok_at: RefCell<HashMap<Uuid, i64>>,
    /// Última checagem dos votos: o fim da espera avisa quando cai entre duas checagens.
    last_vote_check_at: Cell<i64>,
    live_queue_runtime: RefCell<live_queue::LiveQueueRuntime>,
    hunt_monitor: RefCell<Option<hunt_monitor::HuntMonitorWindow>>,
    monitor_readings: RefCell<HashMap<Uuid, hunt_monitor::AccountReading>>,
    /// Conta exibida no cofre de login.
    login_account_id: Cell<Option<Uuid>>,
    login_feedback: RefCell<Option<LoginFeedback>>,
    login_password_revealed: Cell<bool>,
    pending_login_auth: RefCell<Option<PendingLoginAuth>>,
    next_login_auth_id: Cell<u64>,
    catalog_state: RefCell<CatalogUiState>,
    /// Ações da ficha exibida em cada posição (tag dos botões da ficha).
    catalog_cards: RefCell<Vec<CatalogCardActions>>,
    activation_controls: OnceCell<ActivationControls>,
    live_panel_controls: OnceCell<LivePanelControls>,
    pokeafk_hub: OnceCell<PokeAfkHubControls>,
    pokeafk_engine: RefCell<Option<PokeAfkEngineControls>>,
    pokeafk_state: RefCell<PokeAfkRuntimeState>,
    side_panel_mode: Cell<SidePanelMode>,
    panel_session: RefCell<Option<PanelSession>>,
    /// Perfil persistente do painel, criado no primeiro uso e mantido até o fim do
    /// processo para o WebKit gravar os cookies (login) em disco ao sair.
    web_panel_data_store: OnceCell<Retained<WKWebsiteDataStore>>,
    /// Links entregues ao navegador padrão com `--capture-browser-url-for-testing`.
    captured_browser_urls: RefCell<Vec<String>>,
    showing_live_panel: Cell<bool>,
    /// Largura pedida durante o arraste da divisória, antes de ser guardada.
    live_panel_drag_width: Cell<Option<f64>>,
    menu_controls: OnceCell<MenuControls>,
    status_item: RefCell<Option<Retained<NSStatusItem>>>,
    status_menu_actions: RefCell<Vec<(String, isize)>>,
    status_menu_account_ids: RefCell<Vec<Uuid>>,
    webviews: RefCell<HashMap<Uuid, ActiveWebView>>,
    shutdown_data_stores: RefCell<Vec<Retained<WKWebsiteDataStore>>>,
    next_webview_instance_id: Cell<u64>,
    sidebar_account_ids: RefCell<Vec<Uuid>>,
    sidebar_group_ids: RefCell<Vec<Uuid>>,
    history_action_account_ids: RefCell<Vec<Uuid>>,
    grid_slot_account_ids: RefCell<Vec<Uuid>>,
    overlay: Cell<MainOverlay>,
    view_mode: Cell<ViewMode>,
    window_state: Cell<WindowState>,
    new_tab_error: RefCell<Option<String>>,
    sidebar_notice: RefCell<Option<String>>,
    activity_token: RefCell<Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>>,
    workspace_wake_observer_installed: Cell<bool>,
    defer_quit_terminate: Cell<bool>,
    is_terminating: Cell<bool>,
    last_shutdown_closed_webviews: Cell<usize>,
    /// Leituras de RAM por aba e amostragem (#279).
    memory: RefCell<MemoryUiState>,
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
        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _notification: &NSNotification) {
            self.invalidate_chrome();
            self.sync_pokeafk_theme();
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _notification: &NSNotification) {
            self.invalidate_chrome();
        }

        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _sender: &NSWindow) -> bool {
            self.apply_window_state(WindowState::Hidden);
            false
        }

        #[unsafe(method(windowWillMiniaturize:))]
        fn window_will_miniaturize(&self, _notification: &NSNotification) {
            self.ivars().window_state.set(WindowState::Minimized);
            self.sync_popout_windows_visibility(WindowState::Minimized);
            self.relayout_views();
            self.rebuild_status_menu();
        }

        #[unsafe(method(windowDidMiniaturize:))]
        fn window_did_miniaturize(&self, _notification: &NSNotification) {
            self.ivars().window_state.set(WindowState::Minimized);
            self.sync_popout_windows_visibility(WindowState::Minimized);
            self.relayout_views();
            self.rebuild_status_menu();
        }

        #[unsafe(method(windowDidDeminiaturize:))]
        fn window_did_deminiaturize(&self, _notification: &NSNotification) {
            self.ivars().window_state.set(WindowState::Visible);
            self.sync_popout_windows_visibility(WindowState::Visible);
            self.relayout_views();
            self.rebuild_status_menu();
            self.focus_active_surface();
        }

        /// Coberta, oculta ou de volta à tela: liga ou desliga a leitura de RAM.
        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn window_did_change_occlusion_state(&self, _notification: &NSNotification) {
            self.sync_memory_sampling();
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            self.relayout_views();
            self.rebuild_sidebar();
            self.rebuild_info_panel();
        }
    }

    unsafe impl WKNavigationDelegate for AppDelegate {
        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn web_view_did_start_provisional_navigation(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
        ) {
            if let Some(account_id) = self.account_id_for_webview(web_view) {
                self.ivars()
                    .recovery
                    .borrow_mut()
                    .set_last_http_status(account_id, None);
            }
        }

        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn web_view_decide_policy_for_navigation_action(
            &self,
            web_view: &WKWebView,
            navigation_action: &WKNavigationAction,
            decision_handler: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let target_frame = unsafe { navigation_action.targetFrame() };
            let is_main_frame = target_frame
                .as_ref()
                .map(|f| unsafe { f.isMainFrame() })
                .unwrap_or(true);
            let url = navigation_action_url(navigation_action);
            let group_key = self
                .account_id_for_webview(web_view)
                .and_then(|id| self.group_key_for_account(id))
                .unwrap_or_default();

            let decision = evaluate_game_navigation(&group_key, &url, is_main_frame);
            match decision {
                GameNavigationDecision::AllowInTab | GameNavigationDecision::AllowOAuthInTab => {
                    decision_handler.call((WKNavigationActionPolicy::Allow,));
                }
                GameNavigationDecision::OpenExternalBrowser => {
                    decision_handler.call((WKNavigationActionPolicy::Cancel,));
                    let user_link = target_frame.is_none()
                        || unsafe { navigation_action.navigationType() }
                            == WKNavigationType::LinkActivated;
                    if user_link {
                        let _ = self.open_url_in_default_browser(&url);
                    }
                }
                GameNavigationDecision::Block => {
                    decision_handler.call((WKNavigationActionPolicy::Cancel,));
                }
            }
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn web_view_decide_policy_for_navigation_response(
            &self,
            web_view: &WKWebView,
            navigation_response: &WKNavigationResponse,
            decision_handler: &block2::DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            let is_main = unsafe { navigation_response.isForMainFrame() };
            let can_show = unsafe { navigation_response.canShowMIMEType() };
            let response = unsafe { navigation_response.response() };
            let is_http: bool =
                unsafe { msg_send![&*response, isKindOfClass: NSHTTPURLResponse::class()] };
            let mut content_disposition: Option<String> = None;

            if is_http {
                let cd: Option<Retained<NSString>> = unsafe {
                    msg_send![&*response, valueForHTTPHeaderField: ns_string!("Content-Disposition")]
                };
                content_disposition = cd.map(|s| s.to_string());
                if is_main {
                    if let Some(account_id) = self.account_id_for_webview(web_view) {
                        let status_code: NSInteger = unsafe { msg_send![&*response, statusCode] };
                        if let Ok(code_u16) = u16::try_from(status_code) {
                            self.ivars()
                                .recovery
                                .borrow_mut()
                                .set_last_http_status(account_id, Some(code_u16));
                        }
                    }
                }
            }

            if is_download_response(can_show, content_disposition.as_deref()) {
                eprintln!("[idle-hub] download bloqueado em aba de jogo");
                decision_handler.call((WKNavigationResponsePolicy::Cancel,));
                return;
            }

            decision_handler.call((WKNavigationResponsePolicy::Allow,));
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn web_view_did_finish_navigation(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
        ) {
            if self.ivars().is_terminating.get() {
                return;
            }
            if let Some(account_id) = self.account_id_for_webview(web_view) {
                self.handle_webview_did_finish(account_id, web_view);
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn web_view_did_fail_provisional_navigation(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            if self.ivars().is_terminating.get() {
                return;
            }
            if let Some(account_id) = self.account_id_for_webview(web_view) {
                self.handle_webview_navigation_error(
                    account_id,
                    FailureKind::ProvisionalNavigation,
                    error,
                );
            }
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn web_view_did_fail_navigation(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            if self.ivars().is_terminating.get() {
                return;
            }
            if let Some(account_id) = self.account_id_for_webview(web_view) {
                self.handle_webview_navigation_error(account_id, FailureKind::Navigation, error);
            }
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn web_view_web_content_process_did_terminate(&self, web_view: &WKWebView) {
            if self.ivars().is_terminating.get() {
                return;
            }
            if let Some(account_id) = self.account_id_for_webview(web_view) {
                let actions = self.ivars().recovery.borrow_mut().on_recoverable_failure(
                    account_id,
                    FailureKind::WebContentProcessTerminated,
                    "com.apple.WebKit.WebContent encerrado",
                    unix_now(),
                );
                self.execute_recovery_actions(actions);
                self.mark_memory_dirty(None);
            }
        }

        #[unsafe(method(webView:didReceiveAuthenticationChallenge:completionHandler:))]
        fn web_view_did_receive_authentication_challenge(
            &self,
            _web_view: &WKWebView,
            challenge: &NSURLAuthenticationChallenge,
            completion_handler: &block2::DynBlock<
                dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential),
            >,
        ) {
            let allow_loopback_tls = self
                .ivars()
                .context
                .borrow()
                .as_ref()
                .is_some_and(|ctx| ctx.config.trust_loopback_tls_for_testing);

            if allow_loopback_tls {
                let space = challenge.protectionSpace();
                let host = space.host().to_string();
                let method = space.authenticationMethod().to_string();
                let is_loopback = matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1");
                if is_loopback && method == "NSURLAuthenticationMethodServerTrust" {
                    let trust: *mut c_void = unsafe { msg_send![&*space, serverTrust] };
                    if !trust.is_null() {
                        let cred: Option<Retained<NSURLCredential>> = unsafe {
                            msg_send![NSURLCredential::class(), credentialForTrust: trust]
                        };
                        if let Some(cred) = cred {
                            let raw_cred = Retained::as_ptr(&cred) as *mut NSURLCredential;
                            completion_handler.call((
                                NSURLSessionAuthChallengeDisposition::UseCredential,
                                raw_cred,
                            ));
                            return;
                        }
                    }
                }
            }

            completion_handler.call((
                NSURLSessionAuthChallengeDisposition::PerformDefaultHandling,
                std::ptr::null_mut(),
            ));
        }
    }

    unsafe impl WKUIDelegate for AppDelegate {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn game_web_view_create_web_view(
            &self,
            web_view: &WKWebView,
            _configuration: &WKWebViewConfiguration,
            navigation_action: &WKNavigationAction,
            _window_features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            let url = navigation_action_url(navigation_action);
            let group_key = self
                .account_id_for_webview(web_view)
                .and_then(|id| self.group_key_for_account(id))
                .unwrap_or_default();
            match evaluate_game_navigation(&group_key, &url, true) {
                GameNavigationDecision::AllowInTab | GameNavigationDecision::AllowOAuthInTab => {
                    let request = unsafe { navigation_action.request() };
                    let _ = unsafe { web_view.loadRequest(&request) };
                }
                GameNavigationDecision::OpenExternalBrowser => {
                    let _ = self.open_url_in_default_browser(&url);
                }
                GameNavigationDecision::Block => {}
            }
            None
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

        #[unsafe(method(selectViewMode:))]
        fn select_view_mode(&self, sender: &theme::ModeControl) {
            let mode = if sender.selectedSegment() == 0 {
                ViewMode::Focus
            } else {
                ViewMode::Grid
            };
            let window = sender.window();
            let restore_focus = window.as_ref().is_some_and(|window| theme::is_first_responder(sender, window));
            if self.set_view_mode(mode, true).is_err() {
                self.sync_view_mode_controls();
            }
            if let Some(window) = window.filter(|_| restore_focus) {
                window.makeFirstResponder(Some(sender));
            }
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
                    self.grid_header_clicked(tag as usize);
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
            let account_id = id_for_sender_tag(&self.ivars().sidebar_account_ids, sender);
            if let Some(account_id) = account_id {
                let _ = self.select_or_activate_account(account_id);
            }
        }

        #[unsafe(method(selectGroupFromSidebar:))]
        fn action_select_group_from_sidebar(&self, sender: Option<&AnyObject>) {
            let group_id = id_for_sender_tag(&self.ivars().sidebar_group_ids, sender);
            if let Some(group_id) = group_id {
                let _ = self.select_group(group_id);
            }
        }

        #[unsafe(method(toggleGroupDisclosure:))]
        fn action_toggle_group_disclosure(&self, sender: Option<&AnyObject>) {
            let group_id = id_for_sender_tag(&self.ivars().sidebar_group_ids, sender);
            if let Some(group_id) = group_id {
                {
                    let mut collapsed = self.ivars().collapsed_groups.borrow_mut();
                    if !collapsed.remove(&group_id) {
                        collapsed.insert(group_id);
                    }
                }
                self.rebuild_sidebar();
            }
        }

        #[unsafe(method(toggleSidebar:))]
        fn action_toggle_sidebar(&self, _sender: Option<&AnyObject>) {
            let _ = self.update_sidebar_state(SidebarState::toggle_hidden);
        }

        #[unsafe(method(toggleSidebarCompact:))]
        fn action_toggle_sidebar_compact(&self, _sender: Option<&AnyObject>) {
            let _ = self.update_sidebar_state(SidebarState::toggle_compact);
        }

        #[unsafe(method(openAccountPickerMenu:))]
        fn action_open_account_picker_menu(&self, sender: &NSButton) {
            self.show_account_picker_menu(sender);
        }

        #[unsafe(method(selectAccountFromPicker:))]
        fn action_select_account_from_picker(&self, sender: &NSMenuItem) {
            self.select_account_from_picker(sender.tag());
        }

        #[unsafe(method(optimizeMemoryNow:))]
        fn action_optimize_memory_now(&self, _sender: Option<&AnyObject>) {
            self.optimize_memory_tabs(None, None);
        }

        #[unsafe(method(optimizeAccountRamFromSidebar:))]
        fn action_optimize_account_ram_from_sidebar(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) = id_for_sender_tag(&self.ivars().sidebar_account_ids, sender) {
                self.optimize_memory_tabs(None, Some(account_id));
            }
        }

        #[unsafe(method(openGroupCardMenu:))]
        fn action_open_group_card_menu(&self, sender: &NSButton) {
            self.show_group_card_menu(sender);
        }

        #[unsafe(method(refreshGroupFromCardMenu:))]
        fn action_refresh_group_from_card_menu(&self, sender: Option<&AnyObject>) {
            if let Some(group_id) = id_for_sender_tag(&self.ivars().sidebar_group_ids, sender) {
                self.select_group_and_refresh(group_id);
            }
        }

        #[unsafe(method(optimizeGroupRamFromCardMenu:))]
        fn action_optimize_group_ram_from_card_menu(&self, sender: Option<&AnyObject>) {
            if let Some(group_id) = id_for_sender_tag(&self.ivars().sidebar_group_ids, sender) {
                self.optimize_memory_tabs(Some(group_id), None);
            }
        }

        #[unsafe(method(openGroupInGridFromCardMenu:))]
        fn action_open_group_in_grid_from_card_menu(&self, sender: Option<&AnyObject>) {
            if let Some(group_id) = id_for_sender_tag(&self.ivars().sidebar_group_ids, sender) {
                let _ = self.select_group(group_id);
                let _ = self.set_view_mode(ViewMode::Grid, true);
            }
        }

        #[unsafe(method(toggleMuteGroupFromCardMenu:))]
        fn action_toggle_mute_group_from_card_menu(&self, sender: Option<&AnyObject>) {
            if let Some(group_id) = id_for_sender_tag(&self.ivars().sidebar_group_ids, sender) {
                self.toggle_mute_entire_group(group_id);
            }
        }

        #[unsafe(method(openGroupTopIdleVoteFromCardMenu:))]
        fn action_open_group_topidle_vote_from_card_menu(&self, sender: Option<&AnyObject>) {
            if let Some(group_id) = id_for_sender_tag(&self.ivars().sidebar_group_ids, sender) {
                self.vote_for_group_or_account(group_id, None);
            }
        }

        #[unsafe(method(moveGroupUpFromCardMenu:))]
        fn action_move_group_up_from_card_menu(&self, sender: Option<&AnyObject>) {
            if let Some(group_id) = id_for_sender_tag(&self.ivars().sidebar_group_ids, sender) {
                self.move_group_in_sidebar(group_id, -1);
            }
        }

        #[unsafe(method(moveGroupDownFromCardMenu:))]
        fn action_move_group_down_from_card_menu(&self, sender: Option<&AnyObject>) {
            if let Some(group_id) = id_for_sender_tag(&self.ivars().sidebar_group_ids, sender) {
                self.move_group_in_sidebar(group_id, 1);
            }
        }

        #[unsafe(method(voteFromSidebarAccount:))]
        fn action_vote_from_sidebar_account(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) = id_for_sender_tag(&self.ivars().sidebar_account_ids, sender) {
                let group_id = {
                    let guard = self.ivars().context.borrow();
                    guard
                        .as_ref()
                        .and_then(|ctx| ctx.hub.find_account(account_id).ok().flatten())
                        .map(|a| a.group_id)
                };
                if let Some(group_id) = group_id {
                    self.vote_for_group_or_account(group_id, Some(account_id));
                }
            }
        }

        #[unsafe(method(voteFromTopBar:))]
        fn action_vote_from_top_bar(&self, _sender: Option<&AnyObject>) {
            let account = self.ivars().context.borrow().as_ref().and_then(|ctx| {
                ctx.hub.find_account(ctx.hub.selected_account_id()?).ok()?
            });
            if let Some(account) = account {
                self.vote_for_group_or_account(account.group_id, Some(account.id));
            }
        }

        #[unsafe(method(setAccountTagPresetFromSidebar:))]
        fn action_set_account_tag_preset_from_sidebar(&self, sender: &NSMenuItem) {
            let raw = sender.tag();
            if raw < 0 {
                return;
            }
            let acc_idx = raw / 16;
            let code = raw % 16;
            let account_id = self
                .ivars()
                .sidebar_account_ids
                .borrow()
                .get(acc_idx as usize)
                .copied();
            if let Some(account_id) = account_id {
                let new_tag = match code {
                    0 => Some("Principal"),
                    1 => Some("Alt Farm"),
                    2 => Some("Mercado"),
                    3 => Some("Shiny"),
                    _ => None,
                };
                let current_color = {
                    let guard = self.ivars().context.borrow();
                    guard
                        .as_ref()
                        .and_then(|ctx| ctx.hub.find_account(account_id).ok().flatten())
                        .and_then(|a| a.accent_color_idx)
                };
                if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                    let _ = ctx
                        .hub
                        .set_account_customization(account_id, new_tag, current_color);
                }
                self.rebuild_sidebar();
            }
        }

        #[unsafe(method(setAccountColorPresetFromSidebar:))]
        fn action_set_account_color_preset_from_sidebar(&self, sender: &NSMenuItem) {
            let raw = sender.tag();
            if raw < 0 {
                return;
            }
            let acc_idx = raw / 16;
            let code = raw % 16;
            let account_id = self
                .ivars()
                .sidebar_account_ids
                .borrow()
                .get(acc_idx as usize)
                .copied();
            if let Some(account_id) = account_id {
                let new_color = if code >= 15 {
                    None
                } else {
                    Some((code as u8) % 8)
                };
                let current_tag = {
                    let guard = self.ivars().context.borrow();
                    guard
                        .as_ref()
                        .and_then(|ctx| ctx.hub.find_account(account_id).ok().flatten())
                        .and_then(|a| a.custom_tag)
                };
                if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                    let _ = ctx.hub.set_account_customization(
                        account_id,
                        current_tag.as_deref(),
                        new_color,
                    );
                }
                self.rebuild_sidebar();
            }
        }

        #[unsafe(method(moveAccountUpFromSidebar:))]
        fn action_move_account_up_from_sidebar(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) = id_for_sender_tag(&self.ivars().sidebar_account_ids, sender) {
                self.move_account_in_sidebar(account_id, -1);
            }
        }

        #[unsafe(method(moveAccountDownFromSidebar:))]
        fn action_move_account_down_from_sidebar(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) = id_for_sender_tag(&self.ivars().sidebar_account_ids, sender) {
                self.move_account_in_sidebar(account_id, 1);
            }
        }

        #[unsafe(method(selectRamThresholdFromSettings:))]
        fn action_select_ram_threshold_from_settings(&self, sender: &NSButton) {
            let mb = sender.tag().max(256) as u32;
            self.mutate_settings(|s| s.ram_alert_threshold_mb = mb);
            self.refresh_sidebar_memory();
            if self.ivars().overlay.get() == MainOverlay::Settings {
                self.rebuild_settings_panel();
            }
        }

        #[unsafe(method(selectAutoOptimizeHoursFromSettings:))]
        fn action_select_auto_optimize_hours_from_settings(&self, sender: &NSButton) {
            let hours = sender.tag().clamp(0, 24) as u8;
            self.mutate_settings(|s| s.auto_optimize_ram_hours = hours);
            if self.ivars().overlay.get() == MainOverlay::Settings {
                self.rebuild_settings_panel();
            }
        }

        #[unsafe(method(toggleVoteReminderSetting:))]
        fn action_toggle_vote_reminder_setting(&self, sender: &NSButton) {
            let enabled = sender.state() == NSControlStateValueOn;
            self.mutate_settings(|s| s.vote_reminder_enabled = enabled);
            self.rebuild_sidebar();
            self.sync_vote_pill();
        }

        #[unsafe(method(selectAccountFromStatusMenu:))]
        fn action_select_account_from_status_menu(&self, sender: Option<&AnyObject>) {
            let account_id = id_for_sender_tag(&self.ivars().status_menu_account_ids, sender);
            if let Some(account_id) = account_id {
                let _ = self.select_or_activate_account(account_id);
                self.apply_window_state(WindowState::Visible);
            }
        }

        #[unsafe(method(closeSessionFromSidebar:))]
        fn action_close_session_from_sidebar(&self, sender: Option<&AnyObject>) {
            let account_id = id_for_sender_tag(&self.ivars().sidebar_account_ids, sender);
            if let Some(account_id) = account_id {
                let _ = self.close_account_session(account_id);
            }
        }

        #[unsafe(method(closeSelectedSession:))]
        fn action_close_selected_session(&self, _sender: Option<&AnyObject>) {
            if self.ivars().overlay.get() == MainOverlay::None {
                if let Some(account_id) = self.current_selected_account_id() {
                    let _ = self.close_account_session(account_id);
                }
            }
        }

        #[unsafe(method(deleteAccountFromSidebar:))]
        fn action_delete_account_from_sidebar(&self, sender: Option<&AnyObject>) {
            let account_id = id_for_sender_tag(&self.ivars().sidebar_account_ids, sender);
            if let Some(account_id) = account_id {
                // Conta com login no cofre: o usuário confirma que o login sai junto.
                let confirmed = !self.account_has_login(account_id)
                    || self.confirm_destructive(
                        "Remover o perfil e o login salvo?",
                        "Esta conta tem um login guardado no cofre. Remover o perfil também exclui esse login das Chaves deste Mac.",
                        "Remover",
                    );
                if confirmed {
                    let _ = self.delete_account_profile(account_id);
                }
            }
        }

        #[unsafe(method(openLoginFromSidebar:))]
        fn action_open_login_from_sidebar(&self, sender: Option<&AnyObject>) {
            let account_id = id_for_sender_tag(&self.ivars().sidebar_account_ids, sender);
            if let Some(account_id) = account_id {
                let _ = self.open_login_panel(account_id);
            }
        }

        #[unsafe(method(toggleLoginForSelectedAccount:))]
        fn action_toggle_login_for_selected_account(&self, _sender: Option<&AnyObject>) {
            if self.ivars().window_state.get() != WindowState::Visible {
                self.apply_window_state(WindowState::Visible);
            }
            if self.ivars().overlay.get() == MainOverlay::Login {
                self.close_login_panel();
            } else if let Some(account_id) = self.current_selected_account_id() {
                let _ = self.open_login_panel(account_id);
            }
        }

        #[unsafe(method(saveGameLogin:))]
        fn action_save_game_login(&self, _sender: Option<&AnyObject>) {
            let _ = self.save_login_from_panel();
        }

        #[unsafe(method(closeLoginPanel:))]
        fn action_close_login_panel(&self, _sender: Option<&AnyObject>) {
            self.close_login_panel();
        }

        #[unsafe(method(deleteGameLogin:))]
        fn action_delete_game_login(&self, _sender: Option<&AnyObject>) {
            if self.confirm_destructive(
                "Excluir o login salvo desta conta?",
                "O usuário, a senha e a nota serão removidos das Chaves deste Mac. O perfil do jogo continua.",
                "Excluir",
            ) {
                let _ = self.delete_login_from_panel();
            }
        }

        #[unsafe(method(toggleRevealGameLogin:))]
        fn action_toggle_reveal_game_login(&self, _sender: Option<&AnyObject>) {
            if self.ivars().login_password_revealed.get() {
                self.hide_revealed_password();
                self.set_login_feedback(None);
                self.sync_login_panel_controls();
            } else if let Err(message) = self.request_login_secret(LoginSecretAction::Reveal) {
                self.set_login_feedback(Some(LoginFeedback::error(message)));
            }
        }

        #[unsafe(method(copyGameLoginPassword:))]
        fn action_copy_game_login_password(&self, _sender: Option<&AnyObject>) {
            if let Err(message) = self.request_login_secret(LoginSecretAction::Copy) {
                self.set_login_feedback(Some(LoginFeedback::error(message)));
            }
        }

        #[unsafe(method(dismissSidebarNotice:))]
        fn action_dismiss_sidebar_notice(&self, _sender: Option<&AnyObject>) {
            *self.ivars().sidebar_notice.borrow_mut() = None;
            self.rebuild_sidebar();
        }

        #[unsafe(method(toggleHistoryPanel:))]
        fn action_toggle_history_panel(&self, _sender: Option<&AnyObject>) {
            if self.ivars().window_state.get() != WindowState::Visible {
                self.apply_window_state(WindowState::Visible);
            }
            self.toggle_history_panel();
        }

        #[unsafe(method(openHistoryPanel:))]
        fn action_open_history_panel(&self, _sender: Option<&AnyObject>) {
            if self.ivars().window_state.get() != WindowState::Visible {
                self.apply_window_state(WindowState::Visible);
            }
            self.open_history_panel();
        }

        #[unsafe(method(closeHistoryPanel:))]
        fn action_close_history_panel(&self, _sender: Option<&AnyObject>) {
            self.close_history_panel();
        }

        #[unsafe(method(toggleCatalogPanel:))]
        fn action_toggle_catalog_panel(&self, _sender: Option<&AnyObject>) {
            if self.ivars().window_state.get() != WindowState::Visible {
                self.apply_window_state(WindowState::Visible);
            }
            if self.ivars().overlay.get() == MainOverlay::Catalog {
                self.close_catalog_panel();
            } else {
                self.open_catalog_panel();
            }
        }

        #[unsafe(method(closeCatalogPanel:))]
        fn action_close_catalog_panel(&self, _sender: Option<&AnyObject>) {
            self.close_catalog_panel();
        }

        #[unsafe(method(refreshCatalog:))]
        fn action_refresh_catalog(&self, _sender: Option<&AnyObject>) {
            self.spawn_catalog_refresh();
        }

        #[unsafe(method(addAccountFromCatalog:))]
        fn action_add_account_from_catalog(&self, sender: Option<&AnyObject>) {
            if let Some(obj) = sender {
                let tag: isize = unsafe { msg_send![obj, tag] };
                if let Ok(index) = usize::try_from(tag) {
                    self.add_account_from_catalog(index);
                }
            }
        }

        #[unsafe(method(voteOnTopIdleFromCatalog:))]
        fn action_vote_on_topidle_from_catalog(&self, sender: Option<&AnyObject>) {
            if let Some(obj) = sender {
                let tag: isize = unsafe { msg_send![obj, tag] };
                if let Ok(index) = usize::try_from(tag) {
                    let target = self.panel_target_for_click();
                    if let Err(err) = self.vote_on_topidle_from_catalog(index, target) {
                        eprintln!("[idle-hub] votar no TopIdle: {err}");
                    }
                }
            }
        }

        #[unsafe(method(openTopIdleRanking:))]
        fn action_open_topidle_ranking(&self, _sender: Option<&AnyObject>) {
            let target = self.panel_target_for_click();
            if let Err(err) = self.open_topidle_ranking(target) {
                eprintln!("[idle-hub] ranking do TopIdle: {err}");
            }
        }

        #[unsafe(method(toggleLivePanel:))]
        fn action_toggle_live_panel(&self, _sender: Option<&AnyObject>) {
            if self.ivars().side_panel_mode.get() == SidePanelMode::Live {
                self.close_live_panel();
            } else {
                if self.ivars().window_state.get() != WindowState::Visible {
                    self.apply_window_state(WindowState::Visible);
                }
                self.open_live_panel();
            }
        }

        #[unsafe(method(toggleHuntMonitor:))]
        fn action_toggle_hunt_monitor(&self, _sender: Option<&AnyObject>) {
            self.toggle_hunt_monitor();
        }

        #[unsafe(method(togglePokeAfkHub:))]
        fn action_toggle_pokeafk_hub(&self, _sender: Option<&AnyObject>) {
            if self.ivars().window_state.get() != WindowState::Visible {
                self.apply_window_state(WindowState::Visible);
            }
            self.toggle_pokeafk_hub();
        }

        #[unsafe(method(closeWebPanel:))]
        fn action_close_web_panel(&self, _sender: Option<&AnyObject>) {
            self.close_panel_top_layer();
        }

        #[unsafe(method(openLiveChannelPage:))]
        fn action_open_live_channel_page(&self, _sender: Option<&AnyObject>) {
            let target = self.panel_target_for_click();
            self.show_live_from_field(LiveView::Page, target);
        }

        #[unsafe(method(playLiveChannel:))]
        fn action_play_live_channel(&self, _sender: Option<&AnyObject>) {
            let target = self.panel_target_for_click();
            self.show_live_from_field(LiveView::Player, target);
        }

        #[unsafe(method(openLiveInBrowser:))]
        fn action_open_live_in_browser(&self, _sender: Option<&AnyObject>) {
            self.open_panel_page_in_browser();
        }

        #[unsafe(method(reevaluateSessionsNow:))]
        fn action_reevaluate_sessions_now(&self, _sender: Option<&AnyObject>) {
            self.handle_system_wake();
        }

        #[unsafe(method(openAccountFromHistory:))]
        fn action_open_account_from_history(&self, sender: Option<&AnyObject>) {
            let account_id = id_for_sender_tag(&self.ivars().history_action_account_ids, sender);
            if let Some(account_id) = account_id {
                let _ = self.select_or_activate_account(account_id);
            }
        }

        #[unsafe(method(retryAccountFromHistory:))]
        fn action_retry_account_from_history(&self, sender: Option<&AnyObject>) {
            let account_id = id_for_sender_tag(&self.ivars().history_action_account_ids, sender);
            if let Some(account_id) = account_id {
                let _ = self.trigger_manual_retry(account_id);
            }
        }

        #[unsafe(method(accessibilityDisplayOptionsDidChange:))]
        fn accessibility_display_options_did_change(&self, _notification: &NSNotification) {
            if let Some(sidebar) = self.ivars().sidebar_controls.get() {
                for divider in &sidebar.horizontal_dividers {
                    divider.setFillColor(&theme::BORDER.border());
                }
                for (plate, kind) in sidebar.selected_plates.borrow().iter() {
                    theme::style_plate(plate, *kind);
                }
            }
            if let Some(top_bar) = self.ivars().top_bar_controls.get() {
                for divider in [&top_bar.separator, &top_bar.tools_separator] {
                    divider.setFillColor(&theme::BORDER.border());
                }
            }
            if let Some(tiles) = self.ivars().grid_tiles.get() {
                for tile in tiles {
                    tile.divider.setFillColor(&theme::BORDER.border());
                }
            }
            // Cartões das telas sobrepostas; Histórico e Catálogo são refeitos abaixo.
            let cards = [
                self.ivars().new_tab_controls.get().map(|c| c.card.clone()),
                self.ivars().activation_controls.get().map(|c| c.card.clone()),
                self.ivars().login_controls.get().map(|c| c.card.clone()),
            ];
            for card in cards.into_iter().flatten() {
                theme::style_card(&card, theme::RADIUS_XL);
            }
            self.rebuild_info_panel();
            self.relayout_views();
            self.invalidate_chrome();
            self.sync_pokeafk_theme();
        }

        #[unsafe(method(workspaceDidWake:))]
        fn action_workspace_did_wake(&self, _notification: &NSNotification) {
            self.handle_system_wake();
        }

        #[unsafe(method(startDeviceLink:))]
        fn action_start_device_link(&self, _sender: Option<&AnyObject>) {
            self.handle_activation_primary_action();
        }

        #[unsafe(method(cancelDeviceLink:))]
        fn action_cancel_device_link(&self, _sender: Option<&AnyObject>) {
            self.cancel_device_link_flow();
        }

        #[unsafe(method(verifyDeviceLink:))]
        fn action_verify_device_link(&self, _sender: Option<&AnyObject>) {
            self.spawn_verify_device_link(None);
        }

        #[unsafe(method(unlinkDevice:))]
        fn action_unlink_device(&self, _sender: Option<&AnyObject>) {
            self.spawn_unlink_device(None);
        }

        #[unsafe(method(quitApp:))]
        fn action_quit_app(&self, _sender: Option<&AnyObject>) {
            let defer = self.ivars().defer_quit_terminate.get();
            self.quit_app_cleanly(defer);
        }

        // --- Ações da Fase 1: Ajustes, Zoom, Mute, Pop-out, Atualizar todas, Sair da conta, Atualizações ---

        #[unsafe(method(toggleSettingsPanel:))]
        fn action_toggle_settings_panel(&self, _sender: Option<&AnyObject>) {
            if self.ivars().window_state.get() != WindowState::Visible {
                self.apply_window_state(WindowState::Visible);
            }
            self.toggle_settings_panel();
        }

        #[unsafe(method(closeSettingsPanel:))]
        fn action_close_settings_panel(&self, _sender: Option<&AnyObject>) {
            self.close_settings_panel();
        }

        #[unsafe(method(selectDesignThemeFromSettings:))]
        fn action_select_design_theme_from_settings(&self, sender: &NSButton) {
            let chosen = crate::settings::DesignTheme::from_index(sender.tag().max(0) as usize);
            self.mutate_settings(|s| s.design_theme = chosen);
            if let Some(ctrl) = self.ivars().settings_controls.get() {
                *ctrl.feedback_text.borrow_mut() = Some((
                    format!("Tema alterado para {}.", chosen.title()),
                    false,
                ));
            }
            self.apply_design_theme_to_ui();
        }

        #[unsafe(method(toggleAutoReopenSetting:))]
        fn action_toggle_auto_reopen_setting(&self, sender: &NSButton) {
            let enabled = sender.state() == NSControlStateValueOn;
            self.mutate_settings(|s| s.auto_reopen_enabled = enabled);
        }

        #[unsafe(method(saveRecoveryTimeoutsSetting:))]
        fn action_save_recovery_timeouts_setting(&self, _sender: Option<&AnyObject>) {
            self.save_recovery_timeouts_from_settings();
        }

        #[unsafe(method(toggleOpenAccountsOnStartupSetting:))]
        fn action_toggle_open_accounts_on_startup_setting(&self, sender: &NSButton) {
            let enabled = sender.state() == NSControlStateValueOn;
            self.mutate_settings(|s| s.open_accounts_on_startup = enabled);
        }

        #[unsafe(method(selectAudioMuteModeFromSettings:))]
        fn action_select_audio_mute_mode_from_settings(&self, sender: &NSButton) {
            let mode = match sender.tag() {
                1 => AudioMuteMode::MuteGame,
                2 => AudioMuteMode::MuteAll,
                _ => AudioMuteMode::Normal,
            };
            self.mutate_settings(|s| s.audio_mute_mode = mode);
            self.apply_audio_settings_to_all_webviews();
            self.sync_top_bar();
            self.sync_all_popout_headers();
            if self.ivars().overlay.get() == MainOverlay::Settings {
                self.rebuild_settings_panel();
            }
            self.relayout_views();
        }

        #[unsafe(method(toggleAlertsEnabledSetting:))]
        fn action_toggle_alerts_enabled_setting(&self, sender: &NSButton) {
            let enabled = sender.state() == NSControlStateValueOn;
            self.mutate_settings(|s| s.alerts_enabled = enabled);
        }

        #[unsafe(method(toggleAlertSoundEnabledSetting:))]
        fn action_toggle_alert_sound_enabled_setting(&self, sender: &NSButton) {
            let enabled = sender.state() == NSControlStateValueOn;
            self.mutate_settings(|s| s.alert_sound_enabled = enabled);
        }

        #[unsafe(method(clearAccountLoginFromSettings:))]
        fn action_clear_account_login_from_settings(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) =
                id_for_sender_tag(&self.ivars().settings_logout_account_ids, sender)
            {
                let acc_label = self
                    .account_display_name(account_id)
                    .unwrap_or_else(|| "esta conta".to_string());
                if self.confirm_destructive(
                    &format!("Sair da conta “{acc_label}” e limpar dados de login?"),
                    "Cookies, armazenamento local e cache desta conta serão apagados e o jogo será recarregado. O perfil e o histórico continuam salvos.",
                    "Sair da conta",
                ) {
                    let _ = self.clear_account_login_data(account_id);
                }
            }
        }

        #[unsafe(method(clearAccountLoginFromSidebar:))]
        fn action_clear_account_login_from_sidebar(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) = id_for_sender_tag(&self.ivars().sidebar_account_ids, sender) {
                let acc_label = self
                    .account_display_name(account_id)
                    .unwrap_or_else(|| "esta conta".to_string());
                if self.confirm_destructive(
                    &format!("Sair da conta “{acc_label}” e limpar dados de login?"),
                    "Cookies, armazenamento local e cache desta conta serão apagados e o jogo será recarregado. O perfil e o histórico continuam salvos.",
                    "Sair da conta",
                ) {
                    let _ = self.clear_account_login_data(account_id);
                }
            }
        }

        #[unsafe(method(cycleGlobalAudioMuteMode:))]
        fn action_cycle_global_audio_mute_mode(&self, _sender: Option<&AnyObject>) {
            let next = self.current_app_settings().audio_mute_mode.next();
            self.mutate_settings(|s| s.audio_mute_mode = next);
            self.apply_audio_settings_to_all_webviews();
            self.sync_top_bar();
            self.sync_all_popout_headers();
            self.relayout_views();
            if self.ivars().overlay.get() == MainOverlay::Settings {
                self.rebuild_settings_panel();
            }
        }

        #[unsafe(method(toggleMuteFocusedAccount:))]
        fn action_toggle_mute_focused_account(&self, _sender: Option<&AnyObject>) {
            if let Some(account_id) = self.active_target_account_id() {
                let _ = self.toggle_account_mute(account_id);
            }
        }

        #[unsafe(method(toggleMuteGridTile:))]
        fn action_toggle_mute_grid_tile(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) = id_for_sender_tag(&self.ivars().grid_slot_account_ids, sender)
            {
                let _ = self.toggle_account_mute(account_id);
            }
        }

        #[unsafe(method(toggleSyncGridTile:))]
        fn action_toggle_sync_grid_tile(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) = id_for_sender_tag(&self.ivars().grid_slot_account_ids, sender)
            {
                let _ = self.toggle_input_sync_for_account(account_id);
            }
        }

        #[unsafe(method(toggleInputSyncShortcut:))]
        fn action_toggle_input_sync_shortcut(&self, _sender: Option<&AnyObject>) {
            let _ = self.toggle_input_sync_shortcut();
        }

        #[unsafe(method(addAccountExtensionFromSidebar:))]
        fn action_add_account_extension_from_sidebar(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) = id_for_sender_tag(&self.ivars().sidebar_account_ids, sender) {
                self.pick_account_extension(account_id);
            }
        }

        #[unsafe(method(removeAccountExtensionFromSidebar:))]
        fn action_remove_account_extension_from_sidebar(&self, sender: &NSMenuItem) {
            self.remove_account_extension_by_tag(sender.tag());
        }

        #[unsafe(method(toggleMuteAccountFromSidebar:))]
        fn action_toggle_mute_account_from_sidebar(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) = id_for_sender_tag(&self.ivars().sidebar_account_ids, sender) {
                let _ = self.toggle_account_mute(account_id);
            }
        }

        #[unsafe(method(zoomInFocusedAccount:))]
        fn action_zoom_in_focused_account(&self, _sender: Option<&AnyObject>) {
            if let Some(account_id) = self.active_target_account_id() {
                let _ = self.adjust_account_zoom(account_id, ZOOM_STEP_PERCENT as i16);
            }
        }

        #[unsafe(method(zoomOutFocusedAccount:))]
        fn action_zoom_out_focused_account(&self, _sender: Option<&AnyObject>) {
            if let Some(account_id) = self.active_target_account_id() {
                let _ = self.adjust_account_zoom(account_id, -(ZOOM_STEP_PERCENT as i16));
            }
        }

        #[unsafe(method(zoomResetFocusedAccount:))]
        fn action_zoom_reset_focused_account(&self, _sender: Option<&AnyObject>) {
            if let Some(account_id) = self.active_target_account_id() {
                let _ = self.set_account_zoom_exact(account_id, DEFAULT_ZOOM_PERCENT);
            }
        }

        #[unsafe(method(resetZoomAccountFromSidebar:))]
        fn action_reset_zoom_account_from_sidebar(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) = id_for_sender_tag(&self.ivars().sidebar_account_ids, sender) {
                let _ = self.set_account_zoom_exact(account_id, DEFAULT_ZOOM_PERCENT);
            }
        }

        #[unsafe(method(togglePopoutFocusedAccount:))]
        fn action_toggle_popout_focused_account(&self, _sender: Option<&AnyObject>) {
            if let Some(account_id) = self.current_selected_account_id() {
                if self.is_account_popped_out(account_id) {
                    self.reattach_popout_account(account_id);
                } else {
                    let _ = self.pop_out_account(account_id);
                }
            }
        }

        #[unsafe(method(popoutGridTile:))]
        fn action_popout_grid_tile(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) = id_for_sender_tag(&self.ivars().grid_slot_account_ids, sender)
            {
                if self.is_account_popped_out(account_id) {
                    self.reattach_popout_account(account_id);
                } else {
                    let _ = self.pop_out_account(account_id);
                }
            }
        }

        #[unsafe(method(togglePopoutAccountFromSidebar:))]
        fn action_toggle_popout_account_from_sidebar(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) = id_for_sender_tag(&self.ivars().sidebar_account_ids, sender) {
                if self.is_account_popped_out(account_id) {
                    self.reattach_popout_account(account_id);
                } else {
                    let _ = self.pop_out_account(account_id);
                }
            }
        }

        #[unsafe(method(popoutZoomOut:))]
        fn action_popout_zoom_out(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) =
                id_for_sender_tag(&self.ivars().popout_action_account_ids, sender)
            {
                let _ = self.adjust_account_zoom(account_id, -(ZOOM_STEP_PERCENT as i16));
            }
        }

        #[unsafe(method(popoutZoomIn:))]
        fn action_popout_zoom_in(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) =
                id_for_sender_tag(&self.ivars().popout_action_account_ids, sender)
            {
                let _ = self.adjust_account_zoom(account_id, ZOOM_STEP_PERCENT as i16);
            }
        }

        #[unsafe(method(popoutToggleMute:))]
        fn action_popout_toggle_mute(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) =
                id_for_sender_tag(&self.ivars().popout_action_account_ids, sender)
            {
                let _ = self.toggle_account_mute(account_id);
            }
        }

        #[unsafe(method(popoutReloadAccount:))]
        fn action_popout_reload_account(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) =
                id_for_sender_tag(&self.ivars().popout_action_account_ids, sender)
            {
                self.reload_webview_in_place(account_id);
            }
        }

        #[unsafe(method(popoutReturnToGrid:))]
        fn action_popout_return_to_grid(&self, sender: Option<&AnyObject>) {
            if let Some(account_id) =
                id_for_sender_tag(&self.ivars().popout_action_account_ids, sender)
            {
                self.reattach_popout_account(account_id);
            }
        }

        #[unsafe(method(refreshCurrentGroup:))]
        fn action_refresh_current_group(&self, _sender: Option<&AnyObject>) {
            let _ = self.refresh_current_group();
        }

        #[unsafe(method(checkUpdatesNow:))]
        fn action_check_updates_now(&self, _sender: Option<&AnyObject>) {
            self.spawn_update_check(true);
        }

        #[unsafe(method(openUpdateDialog:))]
        fn action_open_update_dialog(&self, _sender: Option<&AnyObject>) {
            self.open_update_sheet();
        }

        #[unsafe(method(closeUpdateDialog:))]
        fn action_close_update_dialog(&self, _sender: Option<&AnyObject>) {
            self.close_update_sheet();
        }

        #[unsafe(method(startUpdateDownload:))]
        fn action_start_update_download(&self, _sender: Option<&AnyObject>) {
            self.start_update_download();
        }

        #[unsafe(method(installLocalBuildNow:))]
        fn action_install_local_build_now(&self, _sender: Option<&AnyObject>) {
            self.install_local_build_now();
        }

        #[unsafe(method(dismissAvailableUpdate:))]
        fn action_dismiss_available_update(&self, _sender: Option<&AnyObject>) {
            self.dismiss_available_update();
        }
    }
);

impl AppDelegate {
    fn new(
        mtm: MainThreadMarker,
        context: RuntimeContext,
        activation: ActivationManager,
    ) -> Retained<Self> {
        let initial_window_state = context.config.initial_window_state;
        let skip_activation = context.config.skip_activation_for_testing;
        let initial_view_mode = context.hub.view_mode();
        let initial_overlay = if context.hub.selected_account_id().is_none() {
            MainOverlay::NewTab
        } else {
            MainOverlay::None
        };
        let initial_settings = context.hub.settings().clone();
        let initial_pokeafk_diag = context
            .hub
            .storage()
            .get_pokeafk_diagnostic_enabled()
            .unwrap_or(false);
        let initial_pokeafk_dock = context
            .hub
            .storage()
            .get_pokeafk_dock_mode()
            .unwrap_or_default();
        let initial_radar_fps = context
            .hub
            .storage()
            .list_recent_radar_fingerprints(2_000)
            .unwrap_or_default();
        let mut recovery_config = RecoveryConfig::new(context.config.reconnect_backoff_ms.clone());
        recovery_config.auto_reopen_enabled = initial_settings.auto_reopen_enabled;
        recovery_config.freeze_timeout_secs = initial_settings.freeze_timeout_secs;
        recovery_config.disconnect_reopen_secs = initial_settings.disconnect_reopen_secs;

        let this = Self::alloc(mtm).set_ivars(AppDelegateIvars {
            context: RefCell::new(Some(context)),
            activation: RefCell::new(activation),
            skip_activation: Cell::new(skip_activation),
            link_listener: RefCell::new(None),
            active_callback_attempt: Arc::new(Mutex::new(None)),
            next_link_attempt_id: Cell::new(1),
            recovery: RefCell::new(RecoveryManager::new(recovery_config)),
            notifier: RefCell::new(None),
            retry_timers: RefCell::new(HashMap::new()),
            window: OnceCell::new(),
            sidebar_controls: OnceCell::new(),
            top_bar_controls: OnceCell::new(),
            sidebar_rows: RefCell::new(Vec::new()),
            collapsed_groups: RefCell::new(HashSet::new()),
            picker_account_ids: RefCell::new(Vec::new()),
            main_area: OnceCell::new(),
            game_container: OnceCell::new(),
            grid_backdrop: OnceCell::new(),
            grid_tiles: OnceCell::new(),
            new_tab_controls: OnceCell::new(),
            history_controls: OnceCell::new(),
            catalog_controls: OnceCell::new(),
            login_controls: OnceCell::new(),
            settings_controls: OnceCell::new(),
            settings_logout_account_ids: RefCell::new(Vec::new()),
            extra_game_module_entries: RefCell::new(Vec::new()),
            input_sync: RefCell::new(InputSyncState::new()),
            update_state: RefCell::new(UpdateUiState::default()),
            update_sheet: OnceCell::new(),
            popout_windows: RefCell::new(HashMap::new()),
            popout_action_account_ids: RefCell::new(Vec::new()),
            heartbeat_timer: RefCell::new(None),
            last_heartbeat_ok_at: RefCell::new(HashMap::new()),
            last_vote_check_at: Cell::new(unix_now()),
            live_queue_runtime: RefCell::default(),
            hunt_monitor: RefCell::default(),
            monitor_readings: RefCell::default(),
            login_account_id: Cell::new(None),
            login_feedback: RefCell::new(None),
            login_password_revealed: Cell::new(false),
            pending_login_auth: RefCell::new(None),
            next_login_auth_id: Cell::new(1),
            catalog_state: RefCell::new(CatalogUiState::default()),
            catalog_cards: RefCell::new(Vec::new()),
            activation_controls: OnceCell::new(),
            live_panel_controls: OnceCell::new(),
            pokeafk_hub: OnceCell::new(),
            pokeafk_engine: RefCell::new(None),
            pokeafk_state: RefCell::new(PokeAfkRuntimeState::new(
                initial_pokeafk_diag,
                initial_pokeafk_dock,
                initial_radar_fps,
            )),
            side_panel_mode: Cell::new(SidePanelMode::Closed),
            panel_session: RefCell::new(None),
            web_panel_data_store: OnceCell::new(),
            captured_browser_urls: RefCell::new(Vec::new()),
            showing_live_panel: Cell::new(false),
            live_panel_drag_width: Cell::new(None),
            menu_controls: OnceCell::new(),
            status_item: RefCell::new(None),
            status_menu_actions: RefCell::new(Vec::new()),
            status_menu_account_ids: RefCell::new(Vec::new()),
            webviews: RefCell::new(HashMap::new()),
            shutdown_data_stores: RefCell::new(Vec::new()),
            next_webview_instance_id: Cell::new(1),
            sidebar_account_ids: RefCell::new(Vec::new()),
            sidebar_group_ids: RefCell::new(Vec::new()),
            history_action_account_ids: RefCell::new(Vec::new()),
            grid_slot_account_ids: RefCell::new(Vec::new()),
            overlay: Cell::new(initial_overlay),
            view_mode: Cell::new(initial_view_mode),
            window_state: Cell::new(initial_window_state),
            new_tab_error: RefCell::new(None),
            sidebar_notice: RefCell::new(None),
            activity_token: RefCell::new(None),
            workspace_wake_observer_installed: Cell::new(false),
            defer_quit_terminate: Cell::new(false),
            is_terminating: Cell::new(false),
            last_shutdown_closed_webviews: Cell::new(0),
            memory: RefCell::new(MemoryUiState::default()),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn setup_runtime(&self) {
        let mtm = MainThreadMarker::from(self);
        let (
            config,
            restored_active_accounts,
            restored_view_mode,
            group_names,
            initial_settings,
            link_tx,
        ) = {
            let guard = self.ivars().context.borrow();
            let ctx = guard.as_ref().expect("RuntimeContext indisponível");
            let groups = ctx.hub.sidebar_groups().unwrap_or_default();
            let group_names: HashMap<Uuid, String> = groups
                .iter()
                .map(|g| (g.group.id, g.group.name.clone()))
                .collect();
            let active = ctx.hub.active_accounts().unwrap_or_default();
            (
                ctx.config.clone(),
                active,
                ctx.hub.view_mode(),
                group_names,
                ctx.hub.settings().clone(),
                ctx.link_event_tx.clone(),
            )
        };

        self.ivars().view_mode.set(restored_view_mode);
        let mut notifier = MacOsNotificationCenter::new(mtm);
        notifier.set_audio_policy(
            initial_settings.alerts_enabled,
            initial_settings.alert_sound_enabled,
            initial_settings.audio_mute_mode,
        );
        notifier.set_click_handler(move |account_id| {
            let _ = link_tx.send(LinkUiEvent::FocusAccountFromNotification { account_id });
            wake_main_thread();
        });
        *self.ivars().notifier.borrow_mut() = Some(notifier);

        let ws_center = NSWorkspace::sharedWorkspace().notificationCenter();
        unsafe {
            ws_center.addObserver_selector_name_object(
                self,
                sel!(workspaceDidWake:),
                Some(NSWorkspaceDidWakeNotification),
                None,
            );
            ws_center.addObserver_selector_name_object(
                self,
                sel!(accessibilityDisplayOptionsDidChange:),
                Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                None,
            );
        }
        self.ivars().workspace_wake_observer_installed.set(true);

        self.setup_main_menu(mtm);
        self.setup_status_item(mtm);
        self.setup_window(mtm);

        let activation_ready = self.activation_allows_games();
        if activation_ready && initial_settings.open_accounts_on_startup {
            for account in &restored_active_accounts {
                let game_name = group_names
                    .get(&account.group_id)
                    .map(String::as_str)
                    .unwrap_or("Jogo");
                self.create_webview_for_account(mtm, account, game_name, config.scheduling_policy);
            }
        }

        let has_selected = self.current_selected_account_id().is_some()
            && !self.ivars().webviews.borrow().is_empty();
        self.ivars().overlay.set(if has_selected {
            MainOverlay::None
        } else {
            MainOverlay::NewTab
        });

        self.sync_activation_ui();
        self.sync_activity_assertion();
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.relayout_views();
        self.rebuild_status_menu();
        self.update_window_title();
        self.apply_window_state(config.initial_window_state);
        self.focus_active_surface();
        self.start_heartbeat_timer();

        // Verificação assíncrona em segundo plano: não bloqueia a abertura offline dos jogos,
        // mas detecta revogação explícita quando o servidor do hub estiver acessível.
        if activation_ready && !self.ivars().skip_activation.get() {
            self.spawn_verify_device_link(None);
        }

        // O catálogo é público: atualiza a cópia local em segundo plano desde o início.
        self.spawn_catalog_refresh();

        // Verifica silenciosamente se há nova versão disponível no GitHub Releases.
        self.spawn_update_check(false);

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
        let settings_item = self.make_menu_item(
            mtm,
            "Ajustes…",
            sel!(toggleSettingsPanel:),
            ",",
            NSEventModifierFlags::Command,
            Some(self),
        );
        app_menu.addItem(&settings_item);
        let check_updates_item = self.make_menu_item(
            mtm,
            "Verificar atualizações…",
            sel!(checkUpdatesNow:),
            "",
            NSEventModifierFlags::empty(),
            Some(self),
        );
        app_menu.addItem(&check_updates_item);
        app_menu.addItem(&NSMenuItem::separatorItem(mtm));
        let verify_link_item = self.make_menu_item(
            mtm,
            "Verificar vínculo do Mac",
            sel!(verifyDeviceLink:),
            "",
            NSEventModifierFlags::empty(),
            Some(self),
        );
        app_menu.addItem(&verify_link_item);
        let unlink_item = self.make_menu_item(
            mtm,
            "Desvincular este Mac",
            sel!(unlinkDevice:),
            "",
            NSEventModifierFlags::empty(),
            Some(self),
        );
        app_menu.addItem(&unlink_item);
        app_menu.addItem(&NSMenuItem::separatorItem(mtm));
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
        let catalog_item = self.make_menu_item(
            mtm,
            "Catálogo de jogos",
            sel!(toggleCatalogPanel:),
            "k",
            NSEventModifierFlags::Command,
            Some(self),
        );
        tabs_menu.addItem(&catalog_item);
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

        let login_item = self.make_menu_item(
            mtm,
            "Cofre de login da conta atual",
            sel!(toggleLoginForSelectedAccount:),
            "L",
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            Some(self),
        );
        tabs_menu.addItem(&login_item);

        let close_tab_item = self.make_menu_item(
            mtm,
            "Encerrar sessão atual",
            sel!(closeSelectedSession:),
            "W",
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            Some(self),
        );
        tabs_menu.addItem(&close_tab_item);
        tabs_menu.addItem(&NSMenuItem::separatorItem(mtm));

        let refresh_group_item = self.make_menu_item(
            mtm,
            "Atualizar todas do grupo",
            sel!(refreshCurrentGroup:),
            "R",
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            Some(self),
        );
        tabs_menu.addItem(&refresh_group_item);

        let sync_controls_item = self.make_menu_item(
            mtm,
            "Sincronizar controles (⇆)",
            sel!(toggleInputSyncShortcut:),
            "S",
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            Some(self),
        );
        tabs_menu.addItem(&sync_controls_item);

        let mute_account_item = self.make_menu_item(
            mtm,
            "Silenciar / ativar som da conta",
            sel!(toggleMuteFocusedAccount:),
            "M",
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            Some(self),
        );
        tabs_menu.addItem(&mute_account_item);

        let popout_account_item = self.make_menu_item(
            mtm,
            "Destacar conta em janela (⧉)",
            sel!(togglePopoutFocusedAccount:),
            "P",
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            Some(self),
        );
        tabs_menu.addItem(&popout_account_item);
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
        view_menu.addItem(&NSMenuItem::separatorItem(mtm));

        let history_item = self.make_menu_item(
            mtm,
            "Histórico de sessões",
            sel!(toggleHistoryPanel:),
            "y",
            NSEventModifierFlags::Command,
            Some(self),
        );
        view_menu.addItem(&history_item);

        let live_item = self.make_menu_item(
            mtm,
            "Painel de lives",
            sel!(toggleLivePanel:),
            "l",
            NSEventModifierFlags::Command | NSEventModifierFlags::Option,
            Some(self),
        );
        view_menu.addItem(&live_item);

        let pokeafk_item = self.make_menu_item(
            mtm,
            "Central pokeAFK",
            sel!(togglePokeAfkHub:),
            "K",
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            Some(self),
        );
        view_menu.addItem(&pokeafk_item);

        let hunt_monitor_item = self.make_menu_item(
            mtm,
            "Monitor de caçadas",
            sel!(toggleHuntMonitor:),
            "m",
            NSEventModifierFlags::Command | NSEventModifierFlags::Option,
            Some(self),
        );
        view_menu.addItem(&hunt_monitor_item);
        view_menu.addItem(&NSMenuItem::separatorItem(mtm));

        let sidebar_toggle_item = self.make_menu_item(
            mtm,
            "Ocultar barra lateral",
            sel!(toggleSidebar:),
            "s",
            NSEventModifierFlags::Command | NSEventModifierFlags::Control,
            Some(self),
        );
        view_menu.addItem(&sidebar_toggle_item);
        let sidebar_compact_item = self.make_menu_item(
            mtm,
            "Compactar barra lateral",
            sel!(toggleSidebarCompact:),
            "s",
            NSEventModifierFlags::Command | NSEventModifierFlags::Option,
            Some(self),
        );
        view_menu.addItem(&sidebar_compact_item);
        view_menu.addItem(&NSMenuItem::separatorItem(mtm));

        let zoom_in_item = self.make_menu_item(
            mtm,
            "Aumentar zoom",
            sel!(zoomInFocusedAccount:),
            "=",
            NSEventModifierFlags::Command,
            Some(self),
        );
        view_menu.addItem(&zoom_in_item);
        let zoom_out_item = self.make_menu_item(
            mtm,
            "Diminuir zoom",
            sel!(zoomOutFocusedAccount:),
            "-",
            NSEventModifierFlags::Command,
            Some(self),
        );
        view_menu.addItem(&zoom_out_item);
        let zoom_reset_item = self.make_menu_item(
            mtm,
            "Zoom padrão (100%)",
            sel!(zoomResetFocusedAccount:),
            "0",
            NSEventModifierFlags::Command,
            Some(self),
        );
        view_menu.addItem(&zoom_reset_item);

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
            history_item,
            catalog_item,
            live_item,
            pokeafk_item,
            hunt_monitor_item,
            settings_item,
            sync_controls_item,
            sidebar_toggle_item,
            sidebar_compact_item,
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

    pub(super) fn sync_status_item_title(&self) {
        let mtm = MainThreadMarker::from(self);
        let status_item = { self.ivars().status_item.borrow().clone() };
        let Some(status_item) = status_item else {
            return;
        };
        let active_count = self.ivars().webviews.borrow().len();
        let (attention_count, reconnecting_count) = {
            let rec = self.ivars().recovery.borrow();
            (rec.attention_count(), rec.reconnecting_count())
        };
        let total_mem_str = self.app_memory().filter(|_| active_count > 0).map(|m| {
            if m.total_bytes >= 1024 * 1024 * 1024 {
                format!(
                    "{:.1}G",
                    (m.total_bytes as f64) / (1024.0 * 1024.0 * 1024.0)
                )
                .replace('.', ",")
            } else {
                format!(
                    "{}M",
                    ((m.total_bytes as f64) / (1024.0 * 1024.0)).round() as u64
                )
            }
        });
        if let Some(button) = status_item.button(mtm) {
            let title = if attention_count > 0 {
                format!("IdleHub {active_count} · !{attention_count}")
            } else if reconnecting_count > 0 {
                format!("IdleHub {active_count} · ↻{reconnecting_count}")
            } else if let Some(mem) = &total_mem_str {
                format!("IdleHub {active_count} · {mem}")
            } else if active_count > 0 {
                format!("IdleHub ({active_count})")
            } else {
                "IdleHub".to_string()
            };
            if button.title().to_string() != title {
                button.setTitle(&NSString::from_str(&title));
            }
        }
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
        let (attention_count, reconnecting_count) = {
            let rec = self.ivars().recovery.borrow();
            (rec.attention_count(), rec.reconnecting_count())
        };
        let view_mode = self.ivars().view_mode.get();
        let window_state = self.ivars().window_state.get();
        let settings = self.current_app_settings();
        let app_mem_label = self
            .app_memory()
            .filter(|_| active_count > 0)
            .map(|m| crate::memory::app_total_label(Some(&m)));
        let last_alert = self
            .ivars()
            .pokeafk_state
            .borrow()
            .last_alert_summary
            .clone();

        self.sync_status_item_title();
        if let Some(button) = status_item.button(mtm) {
            let state_desc = match window_state {
                WindowState::Visible => "janela visível",
                WindowState::Minimized => "janela minimizada",
                WindowState::Hidden => "em segundo plano",
            };
            let mode_desc = match view_mode {
                ViewMode::Focus => "Foco",
                ViewMode::Grid => "Grade",
            };
            let mut tip =
                format!("Idle Hub — {active_count} sessões ativas · {mode_desc} · {state_desc}");
            if let Some(ref mem) = app_mem_label {
                tip.push_str(&format!(" · RAM {mem}"));
            }
            if attention_count > 0 {
                tip.push_str(&format!(" · {attention_count} precisa(m) de atenção"));
            } else if reconnecting_count > 0 {
                tip.push_str(&format!(" · {reconnecting_count} reconectando"));
            }
            if let Some(ref alert) = last_alert {
                tip.push_str(&format!("\nÚltimo alerta: {alert}"));
            }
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
        let ram_part = app_mem_label
            .as_deref()
            .map(|m| format!(" · {m}"))
            .unwrap_or_default();
        let summary_text = match active_count {
            0 => format!("Nenhuma sessão ativa · {window_label}"),
            1 => format!("1 sessão ativa{ram_part} · {mode_label}"),
            n => format!("{n} sessões ativas{ram_part} · {mode_label}"),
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

        if let Some(ref alert) = last_alert {
            let alert_item = self.make_menu_item(
                mtm,
                &format!("Último alerta: {alert}"),
                sel!(showWindow:),
                "",
                NSEventModifierFlags::empty(),
                None,
            );
            alert_item.setEnabled(false);
            menu.addItem(&alert_item);
            next_idx += 1;
        }

        menu.addItem(&NSMenuItem::separatorItem(mtm));
        next_idx += 1;

        // Ações rápidas ao vivo direto da barra de menus (Áudio, Otimizar RAM, Central pokeAFK)
        let mute_item = self.make_menu_item(
            mtm,
            &format!(
                "Áudio: {} (alternar)",
                settings.audio_mute_mode.short_label()
            ),
            sel!(cycleGlobalAudioMuteMode:),
            "",
            NSEventModifierFlags::empty(),
            Some(self),
        );
        menu.addItem(&mute_item);
        actions.push(("cycle_audio".to_string(), next_idx));
        next_idx += 1;

        if active_count > 0 {
            let opt_item = self.make_menu_item(
                mtm,
                "⚡ Otimizar RAM agora",
                sel!(optimizeMemoryNow:),
                "",
                NSEventModifierFlags::empty(),
                Some(self),
            );
            menu.addItem(&opt_item);
            actions.push(("optimize_ram".to_string(), next_idx));
            next_idx += 1;
        }

        if crate::game_modules::has_module_accounts(&groups, GameModuleId::PokeAfk) {
            let pk_item = self.make_menu_item(
                mtm,
                "Abrir Central pokeAFK",
                sel!(togglePokeAfkHub:),
                "",
                NSEventModifierFlags::empty(),
                Some(self),
            );
            menu.addItem(&pk_item);
            actions.push(("open_pokeafk".to_string(), next_idx));
            next_idx += 1;
        }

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

        let history_title = if attention_count > 0 {
            format!("Histórico de sessões (⚠ {attention_count})")
        } else if reconnecting_count > 0 {
            format!("Histórico de sessões (↻ {reconnecting_count})")
        } else {
            "Histórico de sessões".to_string()
        };
        let history_menu_item = self.make_menu_item(
            mtm,
            &history_title,
            sel!(openHistoryPanel:),
            "",
            NSEventModifierFlags::empty(),
            Some(self),
        );
        menu.addItem(&history_menu_item);
        actions.push(("open_history".to_string(), next_idx));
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

            let recovery = self.ivars().recovery.borrow();
            for (group_name, acc) in active_entries {
                let tag = menu_account_ids.len() as isize;
                menu_account_ids.push(acc.id);
                let health = recovery.health_snapshot(acc.id);
                let prefix = health_prefix(&health.state, true);
                let suffix = match &health.state {
                    SessionHealthState::Reconnecting {
                        attempt,
                        max_attempts,
                        ..
                    } => format!(" · reconectando {attempt}/{max_attempts}"),
                    SessionHealthState::AttentionRequired {
                        kind: AttentionKind::LoginRequired,
                        ..
                    } => " · login necessário".to_string(),
                    SessionHealthState::AttentionRequired {
                        kind: AttentionKind::ReconnectExhausted,
                        ..
                    } => " · atenção necessária".to_string(),
                    _ => String::new(),
                };
                let title = format!("{prefix} {group_name} · {}{suffix}", acc.account_name);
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

        let window = HubWindow::create(
            mtm,
            initial_rect,
            style_mask,
            NSBackingStoreType::Buffered,
            false,
        );
        unsafe {
            window.setReleasedWhenClosed(false);
        }
        window.setMinSize(NSSize::new(
            theme::MIN_WINDOW_WIDTH,
            theme::MIN_WINDOW_HEIGHT,
        ));
        window.setBackgroundColor(Some(&theme::BACKGROUND.color()));
        window.setTitle(ns_string!("Idle Hub"));
        window.setDelegate(Some(ProtocolObject::from_ref(self)));

        let root_view = window.contentView().expect("NSWindow sem contentView");
        let root_bounds = root_view.bounds();

        // Barra lateral (expandida, trilho ou oculta) e barra superior com os comandos globais.
        let sidebar_controls = self.build_sidebar(mtm);
        root_view.addSubview(&sidebar_controls.container);
        root_view.addSubview(&sidebar_controls.edge);
        let top_bar_controls = self.build_top_bar(mtm);

        // Área principal (Foco 100% jogo, Grade lado a lado OU painel Nova Aba)
        let main_rect = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(root_bounds.size.width, root_bounds.size.height),
        );
        let main_area = NSView::initWithFrame(NSView::alloc(mtm), main_rect);
        main_area.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        root_view.addSubview(&main_area);

        // Container para WKWebViews (em Foco 100% tela; em Grade, backdrop + 4 molduras atrás das WebViews)
        let game_container = GameKeyAbsorbingView::new_with_frame(mtm, main_area.bounds());
        game_container.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        game_container.setWantsLayer(true);

        let grid_backdrop = make_custom_box(
            mtm,
            game_container.bounds(),
            &theme::BACKGROUND.color(),
            0.0,
        );
        grid_backdrop.setHidden(true);
        game_container.addSubview(&grid_backdrop);

        let mut grid_tiles = Vec::with_capacity(MAX_GRID_TILES);
        for slot in 0..MAX_GRID_TILES {
            grid_tiles.push(self.build_grid_tile_controls(mtm, slot, &game_container));
        }

        main_area.addSubview(&game_container);

        // Painel nativo de Nova Aba (+)
        let new_tab_controls = self.build_new_tab_panel(mtm, main_area.bounds());
        main_area.addSubview(&new_tab_controls.overlay);

        // Painel nativo de Histórico e Estado das Sessões (⌘Y — não polui a área do jogo)
        let history_controls = self.build_history_panel(mtm, main_area.bounds());
        history_controls.overlay.setHidden(true);
        main_area.addSubview(&history_controls.overlay);

        // Painel nativo do Catálogo de jogos (⌘K)
        let catalog_controls = self.build_catalog_panel(mtm, main_area.bounds());
        catalog_controls.overlay.setHidden(true);
        main_area.addSubview(&catalog_controls.overlay);

        // Cofre de login da conta (🔑 na sidebar ou ⌘⇧L)
        let login_controls = self.build_login_panel(mtm, main_area.bounds());
        login_controls.overlay.setHidden(true);
        main_area.addSubview(&login_controls.overlay);

        // Tela dedicada de Ajustes (⌘,)
        let settings_controls = self.build_settings_panel(mtm, main_area.bounds());
        settings_controls.overlay.setHidden(true);
        main_area.addSubview(&settings_controls.overlay);

        // Painel nativo de Ativação / Vínculo do Mac via navegador padrão (primeiro uso ou revogado)
        let activation_controls = self.build_activation_panel(mtm, main_area.bounds());
        activation_controls.overlay.setHidden(true);
        main_area.addSubview(&activation_controls.overlay);

        // Central pokeAFK (UI híbrida: overlay na área principal OU painel lateral redimensionável)
        let pokeafk_hub = self.build_pokeafk_hub(mtm, main_area.bounds(), root_bounds.size.height);
        main_area.addSubview(&pokeafk_hub.main_overlay);

        // Painel de lives: fora da área principal, para os jogos continuarem visíveis ao lado
        let live_panel_controls = self.build_live_panel(mtm, root_bounds.size.height);
        live_panel_controls.divider.setHidden(true);
        live_panel_controls.panel.setHidden(true);
        root_view.addSubview(&live_panel_controls.panel);
        root_view.addSubview(&pokeafk_hub.side_container);
        // A zona de arraste invade 4 pt de cada lado: fica por cima do jogo e do painel.
        root_view.addSubview(&live_panel_controls.divider);

        root_view.addSubview(&top_bar_controls.bar);

        window.setInitialFirstResponder(Some(&new_tab_controls.url_field));

        let _ = self.ivars().sidebar_controls.set(sidebar_controls);
        let _ = self.ivars().top_bar_controls.set(top_bar_controls);
        let _ = self.ivars().main_area.set(main_area);
        let _ = self.ivars().game_container.set(game_container);
        let _ = self.ivars().grid_backdrop.set(grid_backdrop);
        let _ = self.ivars().grid_tiles.set(grid_tiles);
        let _ = self.ivars().new_tab_controls.set(new_tab_controls);
        let _ = self.ivars().history_controls.set(history_controls);
        let _ = self.ivars().catalog_controls.set(catalog_controls);
        let _ = self.ivars().login_controls.set(login_controls);
        let _ = self.ivars().settings_controls.set(settings_controls);
        let _ = self.ivars().activation_controls.set(activation_controls);
        let _ = self.ivars().live_panel_controls.set(live_panel_controls);
        let _ = self.ivars().pokeafk_hub.set(pokeafk_hub);
        let _ = self.ivars().window.set(window);
    }

    fn build_live_panel(&self, mtm: MainThreadMarker, height: f64) -> LivePanelControls {
        let width = LIVE_PANEL_MIN_WIDTH;
        let height = height.max(LIVE_PANEL_HEADER_HEIGHT + 120.0);
        let body_height = height - LIVE_PANEL_HEADER_HEIGHT;
        let pad = theme::SPACE_4;

        let divider = PanelDivider::new(mtm, self);

        let panel = SidePanelView::new_with_frame(
            mtm,
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
        );

        // Cabeçalho sobre `surface`, como a barra superior: título e Fechar; link do canal e
        // Abrir canal (principal); Assistir (só o player) e Abrir no navegador; estado.
        let header = make_custom_box(
            mtm,
            NSRect::new(
                NSPoint::new(0.0, body_height),
                NSSize::new(width, LIVE_PANEL_HEADER_HEIGHT),
            ),
            &theme::SURFACE.color(),
            0.0,
        );
        header.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin,
        );
        let mut rows = Column::new(
            pad,
            width - 2.0 * pad,
            LIVE_PANEL_HEADER_HEIGHT - theme::SPACE_3,
        );
        let title_row = rows.take(theme::CONTROL_HEIGHT, theme::SPACE_2);
        let url_row = rows.take(theme::CONTROL_HEIGHT, theme::SPACE_2);
        let actions_row = rows.take(theme::CONTROL_HEIGHT, theme::SPACE_2);
        let status_row = rows.take(2.0 * Type::Caption.line_height(), 0.0);

        let close_button = self.make_button(
            mtm,
            "Fechar",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(closeWebPanel:),
            -1,
        );
        close_button.setToolTip(Some(ns_string!(
            "Fechar a janela de login aberta ou o painel, liberando a página ou a reprodução (Esc ou ⌘⌥L)"
        )));
        close_button.setAccessibilityHelp(Some(ns_string!(
            "Fecha a janela de login aberta ou o painel e libera a página; atalho Esc ou Comando Option L"
        )));
        place_buttons_right(&[&close_button], width - pad, title_row.origin.y);
        close_button.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        header.addSubview(&close_button);

        let title_label = make_label(
            mtm,
            LIVE_PANEL_TITLE,
            NSRect::new(
                NSPoint::new(
                    pad,
                    title_row.origin.y
                        + (theme::CONTROL_HEIGHT - Type::Heading.line_height()) / 2.0,
                ),
                NSSize::new(
                    close_button.frame().origin.x - pad - theme::SPACE_2,
                    Type::Heading.line_height(),
                ),
            ),
            Type::Heading,
            theme::TEXT_PRIMARY,
        );
        title_label.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        title_label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        header.addSubview(&title_label);

        let channel_button = self.make_button(
            mtm,
            "Abrir canal",
            NSRect::ZERO,
            ButtonStyle::Primary,
            sel!(openLiveChannelPage:),
            -1,
        );
        channel_button.setToolTip(Some(ns_string!(
            "Abrir a página do canal, com chat, no painel (login guardado no perfil do painel); ⌘+clique abre no navegador padrão"
        )));
        channel_button.setAccessibilityLabel(Some(ns_string!("Abrir canal no painel")));
        channel_button.setAccessibilityHelp(Some(ns_string!(
            "Abre a página completa do canal, com chat, ao lado do jogo; com Comando, abre no navegador padrão"
        )));
        place_buttons_right(&[&channel_button], width - pad, url_row.origin.y);
        channel_button.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        header.addSubview(&channel_button);

        let url_field = make_input_field(
            mtm,
            "https://www.twitch.tv/canal ou https://kick.com/canal",
            NSRect::new(
                url_row.origin,
                NSSize::new(
                    channel_button.frame().origin.x - pad - theme::SPACE_2,
                    theme::CONTROL_HEIGHT,
                ),
            ),
        );
        url_field.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        url_field.setAccessibilityLabel(Some(ns_string!("Link do canal da Twitch ou da Kick")));
        url_field.setAccessibilityHelp(Some(ns_string!(
            "Return abre a página do canal, com chat, no painel"
        )));
        unsafe {
            url_field.setTarget(Some(self));
            url_field.setAction(Some(sel!(openLiveChannelPage:)));
        }
        header.addSubview(&url_field);

        let play_button = self.make_button(
            mtm,
            "Assistir",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(playLiveChannel:),
            -1,
        );
        play_button.setToolTip(Some(ns_string!(
            "Carregar só o player da live no painel, sem chat; ⌘+clique abre o canal no navegador padrão"
        )));
        play_button.setAccessibilityLabel(Some(ns_string!("Assistir só o player")));
        play_button.setAccessibilityHelp(Some(ns_string!(
            "Carrega só o player da live no painel, sem chat; com Comando, abre o canal no navegador padrão"
        )));
        let play_w = play_button.fitting_width();
        play_button.setFrame(NSRect::new(
            actions_row.origin,
            NSSize::new(play_w, theme::CONTROL_HEIGHT),
        ));
        header.addSubview(&play_button);

        let browser_button = self.make_button(
            mtm,
            "Abrir no navegador",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(openLiveInBrowser:),
            -1,
        );
        browser_button.setToolTip(Some(ns_string!(
            "Abrir no navegador padrão a página exibida no painel (ou o canal do link)"
        )));
        browser_button.setAccessibilityHelp(Some(ns_string!(
            "Abre no navegador padrão a página exibida no painel ou o canal do link"
        )));
        browser_button.setFrame(NSRect::new(
            NSPoint::new(pad + play_w + theme::SPACE_2, actions_row.origin.y),
            NSSize::new(browser_button.fitting_width(), theme::CONTROL_HEIGHT),
        ));
        header.addSubview(&browser_button);

        let status_label = make_wrapping_label(
            mtm,
            LIVE_PANEL_IDLE_MESSAGE,
            status_row,
            Type::Caption,
            theme::TEXT_SECONDARY,
        );
        status_label.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        header.addSubview(&status_label);

        let header_rule = make_hairline(
            mtm,
            NSRect::new(NSPoint::ZERO, NSSize::new(width, theme::BORDER_WIDTH)),
        );
        header_rule.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        header.addSubview(&header_rule);
        panel.addSubview(&header);

        // Corpo: estado vazio enquanto nada é carregado; a WKWebView entra aqui após Abrir
        // canal, Assistir ou um link do TopIdle
        let body = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, body_height)),
        );
        body.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        let placeholder_height = 6.0 * Type::Body.line_height();
        let placeholder_label = make_wrapping_label(
            mtm,
            "Aceita links de twitch.tv e kick.com: Abrir canal mostra a página com chat; Assistir, só o player. A votação e o ranking do TopIdle (⌘K) também abrem aqui. O perfil do painel, separado das contas de jogo, guarda o login; fechar o painel encerra a página. Arraste a divisória à esquerda para mudar a largura.",
            NSRect::new(
                NSPoint::new(
                    theme::SPACE_6,
                    ((body_height - placeholder_height) / 2.0).max(0.0).round(),
                ),
                NSSize::new(width - 2.0 * theme::SPACE_6, placeholder_height),
            ),
            Type::Body,
            theme::TEXT_SECONDARY,
        );
        placeholder_label.setAlignment(NSTextAlignment::Center);
        placeholder_label.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewMinYMargin
                | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        body.addSubview(&placeholder_label);
        panel.addSubview(&body);

        unsafe {
            url_field.setNextKeyView(Some(&channel_button));
            channel_button.setNextKeyView(Some(&play_button));
            play_button.setNextKeyView(Some(&browser_button));
            browser_button.setNextKeyView(Some(&close_button));
            close_button.setNextKeyView(Some(&divider));
            divider.setNextKeyView(Some(&url_field));
        }

        LivePanelControls {
            divider,
            panel,
            title_label,
            url_field,
            channel_button: Retained::into_super(channel_button),
            play_button: Retained::into_super(play_button),
            browser_button,
            close_button: Retained::into_super(close_button),
            status_label,
            body,
            placeholder_label,
        }
    }

    pub(super) fn is_side_panel_open(&self) -> bool {
        self.ivars().side_panel_mode.get() != SidePanelMode::Closed
    }

    fn open_live_panel(&self) {
        self.ivars().side_panel_mode.set(SidePanelMode::Live);
        self.ivars().showing_live_panel.set(true);
        self.after_live_panel_toggle();
        if let (Some(window), Some(controls)) = (
            self.ivars().window.get(),
            self.ivars().live_panel_controls.get(),
        ) {
            let _ = window.makeFirstResponder(Some(&controls.url_field));
        }
    }

    /// Fecha o painel e libera a WebView (e o processo WebContent dela). O perfil
    /// do painel, com o login, continua salvo.
    fn close_live_panel(&self) {
        if self.ivars().side_panel_mode.get() == SidePanelMode::Live {
            self.ivars().side_panel_mode.set(SidePanelMode::Closed);
        }
        if !self.ivars().showing_live_panel.replace(false) {
            return;
        }
        self.release_panel_webview();
        self.set_live_status(LIVE_PANEL_IDLE_MESSAGE, LiveStatusTone::Info, false);
        self.after_live_panel_toggle();
        self.focus_active_surface();
    }

    fn after_live_panel_toggle(&self) {
        self.sync_view_mode_controls();
        self.relayout_views();
        self.rebuild_info_panel();
    }

    /// **Abrir canal** (`LiveView::Page`) ou **Assistir** (`LiveView::Player`) com o
    /// link do campo. O painel carrega só URLs construídas do canal validado; com
    /// `PanelTarget::Browser` (⌘+clique), o canal vai para o navegador padrão.
    /// As sessões de jogo não são recarregadas.
    fn show_live_from_field(&self, view: LiveView, target: PanelTarget) {
        if target == PanelTarget::Browser {
            self.open_live_channel_in_browser();
            return;
        }
        let Some(controls) = self.ivars().live_panel_controls.get() else {
            return;
        };
        match parse_live_channel_link(&controls.url_field.stringValue().to_string()) {
            Ok(channel) => {
                controls
                    .url_field
                    .setStringValue(&NSString::from_str(&channel.page_url()));
                self.start_panel_webview(match view {
                    LiveView::Page => PanelPage::LivePage(channel),
                    LiveView::Player => PanelPage::LivePlayer(channel),
                });
            }
            Err(err) => self.set_live_status(&err.to_string(), LiveStatusTone::Error, false),
        }
    }

    /// Perfil WebKit persistente do painel: o mesmo UUID a cada abertura (guardado
    /// no estado do hub), nunca o de uma conta de jogo.
    fn web_panel_data_store(&self) -> Option<Retained<WKWebsiteDataStore>> {
        if let Some(store) = self.ivars().web_panel_data_store.get() {
            return Some(store.clone());
        }
        let uuid = self
            .ivars()
            .context
            .borrow()
            .as_ref()?
            .hub
            .web_panel_data_store_uuid();
        let mtm = MainThreadMarker::from(self);
        let ns_uuid = nsuuid_from_uuid(uuid);
        let store = unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&ns_uuid, mtm) };
        Some(
            self.ivars()
                .web_panel_data_store
                .get_or_init(|| store)
                .clone(),
        )
    }

    fn web_panel_data_store_uuid(&self) -> Option<Uuid> {
        self.ivars()
            .context
            .borrow()
            .as_ref()
            .map(|ctx| ctx.hub.web_panel_data_store_uuid())
    }

    /// Devolve o `WKWebsiteDataStore` adequado para a página do painel:
    /// - Votação TopIdle de uma conta específica usa perfil isolado por conta (`account_id`),
    ///   separado das outras contas e também separado do perfil do jogo.
    /// - Lives e TopIdle global (catálogo/ranking) usam o perfil persistente do painel.
    fn data_store_for_panel_page(&self, page: &PanelPage) -> Option<Retained<WKWebsiteDataStore>> {
        if let PanelPage::TopIdle {
            account_id: Some(acc_id),
            ..
        } = page
        {
            let mtm = MainThreadMarker::from(self);
            let store_uuid = crate::topidle::topidle_data_store_uuid_for_account(*acc_id);
            let ns_uuid = nsuuid_from_uuid(store_uuid);
            return Some(unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&ns_uuid, mtm) });
        }
        self.web_panel_data_store()
    }

    /// Conta cujo perfil de votação está aberto no painel, se houver.
    fn panel_topidle_account(&self) -> Option<Uuid> {
        match self.ivars().panel_session.borrow().as_ref()?.page {
            PanelPage::TopIdle { account_id, .. } => account_id,
            _ => None,
        }
    }

    fn start_panel_webview(&self, page: PanelPage) {
        let mtm = MainThreadMarker::from(self);
        let Some(controls) = self.ivars().live_panel_controls.get() else {
            return;
        };
        let Some(data_store) = self.data_store_for_panel_page(&page) else {
            self.set_live_status(
                "Perfil do painel indisponível.",
                LiveStatusTone::Error,
                true,
            );
            return;
        };
        self.release_panel_webview();

        // Perfil próprio do painel: cookies e armazenamento ficam fora dos perfis
        // dos jogos e persistem entre aberturas (o login do TopIdle, da Twitch ou da
        // Kick continua salvo). Nenhum handler do hub é exposto; na Twitch, um script só grava
        // as preferências de qualidade e volume do player (modo leve da aba Lives).
        let wk_config = unsafe { WKWebViewConfiguration::new(mtm) };
        unsafe {
            wk_config
                .setApplicationNameForUserAgent(Some(ns_string!("Version/18.3 Safari/605.1.15")));
            wk_config.setWebsiteDataStore(&data_store);
            wk_config
                .preferences()
                .setJavaScriptCanOpenWindowsAutomatically(true);
        }
        if page.live_channel().map(LiveChannel::service) == Some(LiveService::Twitch) {
            let source = crate::live_queue::twitch_player_prefs_js(self.live_queue().light_mode);
            unsafe {
                let script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                    WKUserScript::alloc(mtm),
                    &NSString::from_str(&source),
                    WKUserScriptInjectionTime::AtDocumentStart,
                    true,
                );
                wk_config.userContentController().addUserScript(&script);
            }
        }
        let webview = unsafe {
            WKWebView::initWithFrame_configuration(
                WKWebView::alloc(mtm),
                controls.body.bounds(),
                &wk_config,
            )
        };
        let delegate = PanelNavigationDelegate::new(mtm, self, page.site());
        unsafe {
            webview.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            webview.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        }
        webview.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        controls.placeholder_label.setHidden(true);
        controls.body.addSubview(&webview);

        let load_url = page.load_url();
        let title = match &page {
            PanelPage::LivePage(_) | PanelPage::LivePlayer(_) => LIVE_PANEL_TITLE.to_string(),
            PanelPage::TopIdle { .. } => page.label(),
        };
        controls
            .title_label
            .setStringValue(&NSString::from_str(&title));
        self.set_live_status(
            &format!("Carregando {}…", page.label()),
            LiveStatusTone::Info,
            false,
        );
        *self.ivars().panel_session.borrow_mut() = Some(PanelSession {
            page,
            webview: webview.clone(),
            popup: None,
            load_failed: false,
            navigation_delegate: delegate,
        });

        if let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(&load_url)) {
            let request = NSURLRequest::requestWithURL(&ns_url);
            let _ = unsafe { webview.loadRequest(&request) };
        }
        self.mark_memory_dirty(None);
    }

    /// Remove a WebView do painel (e a janela de login, se aberta) da hierarquia e
    /// solta a última referência a ela, encerrando mídia, rede e o processo
    /// WebContent associado.
    fn release_panel_webview(&self) {
        let Some(session) = self.ivars().panel_session.borrow_mut().take() else {
            return;
        };
        for webview in session
            .popup
            .iter()
            .chain(std::iter::once(&session.webview))
        {
            unsafe {
                webview.setNavigationDelegate(None);
                webview.setUIDelegate(None);
                webview.stopLoading();
                webview.pauseAllMediaPlaybackWithCompletionHandler(None);
                webview.closeAllMediaPresentationsWithCompletionHandler(None);
            }
        }
        if let Some(controls) = self.ivars().live_panel_controls.get() {
            if let Some(window) = self.ivars().window.get() {
                let webview_has_focus = window.firstResponder().is_some_and(|responder| {
                    responder.downcast_ref::<NSView>().is_some_and(|view| {
                        view.isDescendantOf(&session.webview)
                            || session
                                .popup
                                .as_ref()
                                .is_some_and(|popup| view.isDescendantOf(popup))
                    })
                });
                if webview_has_focus {
                    let _ = window.makeFirstResponder(Some(&controls.url_field));
                }
            }
            controls.placeholder_label.setHidden(false);
            controls
                .title_label
                .setStringValue(&NSString::from_str(LIVE_PANEL_TITLE));
        }
        if let Some(popup) = &session.popup {
            popup.removeFromSuperview();
        }
        session.webview.removeFromSuperview();
        self.mark_memory_dirty(None);
    }

    /// Janela pedida pela página do painel (`window.open` ou `target=_blank`).
    /// Hosts do site carregado abrem sobre a página, no próprio painel; os demais,
    /// no navegador padrão.
    fn open_panel_popup(
        &self,
        site: PanelSite,
        configuration: &WKWebViewConfiguration,
        url: &str,
    ) -> Option<Retained<WKWebView>> {
        if !site.allows(url) {
            self.handle_panel_navigation_blocked(site, url, true);
            return None;
        }
        if matches!(site, PanelSite::Live(_)) {
            // Uma janela nova cobriria a página ou o player (o login da Twitch é um
            // diálogo da página e o da Kick navega no quadro principal): o link
            // segue no navegador padrão.
            self.open_link_outside_panel(url);
            return None;
        }
        let mtm = MainThreadMarker::from(self);
        let controls = self.ivars().live_panel_controls.get()?;
        let delegate = {
            let session = self.ivars().panel_session.borrow();
            session.as_ref()?.navigation_delegate.clone()
        };
        let popup = unsafe {
            WKWebView::initWithFrame_configuration(
                WKWebView::alloc(mtm),
                controls.body.bounds(),
                configuration,
            )
        };
        unsafe {
            popup.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            popup.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        }
        popup.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        let previous = self
            .ivars()
            .panel_session
            .borrow_mut()
            .as_mut()?
            .popup
            .replace(popup.clone());
        if let Some(previous) = previous {
            Self::discard_popup(&previous);
        }
        controls.body.addSubview(&popup);
        self.set_live_status(
            "Janela de login aberta no painel. Ela fecha sozinha ao concluir; Fechar (ou Esc) volta para a página.",
            LiveStatusTone::Info,
            false,
        );
        self.mark_memory_dirty(None);
        Some(popup)
    }

    /// `window.close()` da janela de login: volta para a página do painel.
    fn close_panel_popup(&self, web_view: &WKWebView) {
        let (popup, main) = {
            let mut session = self.ivars().panel_session.borrow_mut();
            let Some(session) = session.as_mut() else {
                return;
            };
            if !session
                .popup
                .as_ref()
                .is_some_and(|popup| std::ptr::eq(&**popup, web_view))
            {
                return;
            }
            (session.popup.take(), session.webview.clone())
        };
        if let Some(popup) = popup {
            let popup_had_focus = self.ivars().window.get().is_some_and(|window| {
                window.firstResponder().is_some_and(|responder| {
                    responder
                        .downcast_ref::<NSView>()
                        .is_some_and(|view| view.isDescendantOf(&popup))
                })
            });
            Self::discard_popup(&popup);
            if popup_had_focus {
                if let Some(window) = self.ivars().window.get() {
                    let _ = window.makeFirstResponder(Some(&main));
                }
            }
        }
        self.handle_panel_did_finish(&main);
        self.mark_memory_dirty(None);
    }

    fn discard_popup(popup: &WKWebView) {
        unsafe {
            popup.setNavigationDelegate(None);
            popup.setUIDelegate(None);
            popup.stopLoading();
        }
        popup.removeFromSuperview();
    }

    /// `webview` é a página principal do painel (não a janela de login).
    fn is_panel_main_webview(&self, webview: &WKWebView) -> bool {
        self.ivars()
            .panel_session
            .borrow()
            .as_ref()
            .is_some_and(|session| std::ptr::eq(&*session.webview, webview))
    }

    /// **Abrir no navegador** do painel: a página exibida vai para o navegador
    /// padrão (o mesmo link validado do TopIdle ou a página oficial do canal); sem
    /// página do TopIdle, vale o canal informado no campo.
    fn open_panel_page_in_browser(&self) {
        let topidle_url = match self.ivars().panel_session.borrow().as_ref() {
            Some(PanelSession {
                page: PanelPage::TopIdle { url, .. },
                ..
            }) => Some(url.clone()),
            _ => None,
        };
        let Some(url) = topidle_url else {
            self.open_live_channel_in_browser();
            return;
        };
        match self.open_topidle_link(&url, None, PanelTarget::Browser) {
            Ok(_) => self.set_live_status(
                "Página do TopIdle aberta no navegador padrão.",
                LiveStatusTone::Info,
                false,
            ),
            Err(err) => self.set_live_status(
                &format!("Não foi possível abrir o navegador padrão do macOS ({err})."),
                LiveStatusTone::Error,
                true,
            ),
        }
    }

    fn open_live_channel_in_browser(&self) {
        let Some(controls) = self.ivars().live_panel_controls.get() else {
            return;
        };
        let channel = match parse_live_channel_link(&controls.url_field.stringValue().to_string()) {
            Ok(channel) => channel,
            Err(err) => {
                self.set_live_status(&err.to_string(), LiveStatusTone::Error, false);
                return;
            }
        };
        let (_, opened) = self.open_url_in_default_browser(&channel.page_url());
        if opened {
            self.set_live_status(
                &format!("{} aberto no navegador padrão.", channel.label()),
                LiveStatusTone::Info,
                false,
            );
        } else {
            self.set_live_status(
                "Não foi possível abrir o navegador padrão do macOS.",
                LiveStatusTone::Error,
                true,
            );
        }
    }

    fn handle_panel_did_finish(&self, webview: &WKWebView) {
        let message = {
            let session = self.ivars().panel_session.borrow();
            match session.as_ref() {
                Some(session)
                    if !session.load_failed
                        && session.popup.is_none()
                        && std::ptr::eq(&*session.webview, webview) =>
                {
                    match &session.page {
                        PanelPage::LivePage(channel) => format!(
                            "{} no painel, com chat. O login fica salvo no perfil do painel; ⌘+clique ou Abrir no navegador usa o navegador padrão.",
                            channel.label()
                        ),
                        PanelPage::LivePlayer(channel) => format!(
                            "{} no painel. Use os controles do player para pausar ou ajustar o volume.",
                            channel.label()
                        ),
                        PanelPage::TopIdle { .. } => format!(
                            "{} no painel. O login fica salvo no perfil do painel; ⌘+clique ou Abrir no navegador usa o navegador padrão.",
                            session.page.label()
                        ),
                    }
                }
                _ => return,
            }
        };
        self.set_live_status(&message, LiveStatusTone::Info, false);
    }

    fn handle_panel_load_failed(&self, webview: &WKWebView, reason: String) {
        if !self.is_panel_main_webview(webview) {
            return;
        }
        let message = {
            let mut session = self.ivars().panel_session.borrow_mut();
            let Some(session) = session.as_mut() else {
                return;
            };
            session.load_failed = true;
            match session.page {
                PanelPage::LivePage(_) => format!(
                    "Não foi possível abrir a página do canal no painel ({reason}). Use Abrir no navegador."
                ),
                PanelPage::LivePlayer(_) => format!(
                    "Reprodução interna indisponível ({reason}). Use Abrir no navegador."
                ),
                PanelPage::TopIdle { .. } => format!(
                    "Não foi possível carregar o TopIdle no painel ({reason}). Use Abrir no navegador."
                ),
            }
        };
        self.set_live_status(&message, LiveStatusTone::Error, true);
    }

    /// Navegação recusada pela política do painel. Um link do usuário para fora do
    /// site carregado segue no navegador padrão (só `https://`); o resto é bloqueado.
    fn handle_panel_navigation_blocked(&self, site: PanelSite, url: &str, user_link: bool) {
        if user_link && self.open_link_outside_panel(url) {
            return;
        }
        self.set_live_status(
            &format!(
                "O painel só abre {}. Use Abrir no navegador para continuar fora do hub.",
                site.allowed_pages()
            ),
            LiveStatusTone::Error,
            true,
        );
    }

    /// Gancho de teste (`web_panel_cookie_for_testing`): com `value`, grava no perfil
    /// do painel um cookie persistente `name` de `topidle.com`; depois procura o
    /// cookie no perfil do painel e no de cada jogo aberto, para provar que o perfil
    /// do painel persiste entre aberturas e não se mistura com os jogos.
    fn web_panel_cookie_for_testing(
        &self,
        name: String,
        value: Option<String>,
        reply_tx: mpsc::Sender<ControlResponse>,
    ) {
        let (Some(panel_store), Some(panel_uuid)) = (
            self.web_panel_data_store(),
            self.web_panel_data_store_uuid(),
        ) else {
            let _ = reply_tx.send(ControlResponse::err("perfil do painel indisponível"));
            return;
        };
        let mut profiles = vec![CookieProbe {
            kind: "web_panel",
            account_id: None,
            data_store_uuid: panel_uuid,
            store: panel_store.clone(),
        }];
        profiles.extend(
            self.ivars()
                .webviews
                .borrow()
                .values()
                .map(|active| CookieProbe {
                    kind: "game",
                    account_id: Some(active.account_id),
                    data_store_uuid: active.data_store_uuid,
                    store: active.data_store.clone(),
                }),
        );
        profiles.reverse();
        let Some(value) = value else {
            probe_cookie(profiles, name, Vec::new(), reply_tx);
            return;
        };
        let Some(cookie) = persistent_test_cookie(&name, &value) else {
            let _ = reply_tx.send(ControlResponse::err("cookie de teste inválido"));
            return;
        };
        let pending = Cell::new(Some((profiles, name, reply_tx)));
        let stored = RcBlock::new(move || {
            if let Some((profiles, name, reply_tx)) = pending.take() {
                probe_cookie(profiles, name, Vec::new(), reply_tx);
            }
        });
        unsafe {
            panel_store
                .httpCookieStore()
                .setCookie_completionHandler(&cookie, Some(&stored));
        }
    }

    /// Entrega ao navegador padrão um link que a página do painel abriu para fora
    /// dele (somente `https://`, sem credenciais nem porta).
    fn open_link_outside_panel(&self, url: &str) -> bool {
        let Some(host) = secure_web_host(url) else {
            return false;
        };
        let (_, opened) = self.open_url_in_default_browser(url);
        if opened {
            self.set_live_status(
                &format!("Link de {host} aberto no navegador padrão."),
                LiveStatusTone::Info,
                false,
            );
        }
        opened
    }

    /// **Fechar** (e Esc) do painel: fecha primeiro a janela de login sobreposta,
    /// se houver; senão, o painel.
    fn close_panel_top_layer(&self) {
        if self.ivars().side_panel_mode.get() == SidePanelMode::PokeAfk {
            self.close_pokeafk_hub();
            return;
        }
        let popup = self
            .ivars()
            .panel_session
            .borrow()
            .as_ref()
            .and_then(|session| session.popup.clone());
        match popup {
            Some(popup) => self.close_panel_popup(&popup),
            None => self.close_live_panel(),
        }
    }

    fn set_live_status(&self, message: &str, tone: LiveStatusTone, offer_browser: bool) {
        let Some(controls) = self.ivars().live_panel_controls.get() else {
            return;
        };
        controls
            .status_label
            .setStringValue(&NSString::from_str(message));
        let color = match tone {
            LiveStatusTone::Info => theme::TEXT_SECONDARY,
            LiveStatusTone::Error => Tone::Danger.text(),
        };
        controls.status_label.setTextColor(Some(&color.color()));
        // Quando a página falha, Abrir no navegador vira a ação principal.
        controls.browser_button.set_style(if offer_browser {
            ButtonStyle::Primary
        } else {
            ButtonStyle::Bordered
        });
    }

    fn build_new_tab_panel(&self, mtm: MainThreadMarker, bounds: NSRect) -> NewTabControls {
        let overlay = NSView::initWithFrame(NSView::alloc(mtm), bounds);
        overlay.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );

        let card = make_card(
            mtm,
            centered_card_rect(bounds, NEW_TAB_CARD_WIDTH, NEW_TAB_CARD_HEIGHT),
            theme::RADIUS_XL,
        );
        let pad = theme::SPACE_6;
        let mut column = Column::new(
            pad,
            NEW_TAB_CARD_WIDTH - 2.0 * pad,
            NEW_TAB_CARD_HEIGHT - pad,
        );

        let heading = make_label(
            mtm,
            "Abrir nova aba de jogo",
            column.take(Type::Title.line_height(), theme::SPACE_2),
            Type::Title,
            theme::TEXT_PRIMARY,
        );
        card.addSubview(&heading);

        let subtitle = make_wrapping_label(
            mtm,
            "Informe a URL HTTPS do jogo. Cada aba roda em um perfil isolado e cada jogo permite até 4 sessões simultâneas.",
            column.take(2.0 * Type::Body.line_height(), theme::SPACE_4),
            Type::Body,
            theme::TEXT_SECONDARY,
        );
        card.addSubview(&subtitle);

        let field = |label: &str, placeholder: &str, column: &mut Column| {
            let label = make_label(
                mtm,
                label,
                column.take(Type::Label.line_height(), theme::SPACE_1),
                Type::Label,
                theme::TEXT_PRIMARY,
            );
            card.addSubview(&label);
            let field = make_input_field(
                mtm,
                placeholder,
                column.take(theme::CONTROL_HEIGHT, theme::SPACE_3),
            );
            card.addSubview(&field);
            field
        };
        let url_field = field(
            "URL HTTPS do jogo",
            "https://pmotschmann.github.io/Evolve/",
            &mut column,
        );
        let game_name_field = field(
            "Nome do jogo (opcional)",
            "Ex.: Evolve Idle (se vazio, usa o domínio)",
            &mut column,
        );
        let account_name_field = field(
            "Nome ou identificação da conta (opcional)",
            "Ex.: Principal, Farm 2 (se vazio, gera Conta 1, Conta 2...)",
            &mut column,
        );

        // Aviso inline de erro/orientação (URL não-HTTPS ou limite 4/4 atingido)
        column.top -= theme::SPACE_1;
        let (error_box, error_label) = make_notice(
            mtm,
            column.take(NOTICE_HEIGHT, theme::SPACE_4),
            Tone::Danger,
        );
        error_box.setHidden(true);
        card.addSubview(&error_box);
        debug_assert!(column.top >= pad + theme::CONTROL_HEIGHT);

        let submit_button = self.make_button(
            mtm,
            "Abrir jogo",
            NSRect::ZERO,
            ButtonStyle::Primary,
            sel!(submitNewTab:),
            -1,
        );
        submit_button.setKeyEquivalent(ns_string!("\r"));
        card.addSubview(&submit_button);

        let cancel_button = self.make_button(
            mtm,
            "Cancelar",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(cancelNewTab:),
            -1,
        );
        cancel_button.setKeyEquivalent(ns_string!("\u{1b}"));
        card.addSubview(&cancel_button);
        place_buttons_right(
            &[&submit_button, &cancel_button],
            NEW_TAB_CARD_WIDTH - pad,
            pad,
        );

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
            cancel_button: Retained::into_super(cancel_button),
            submit_button: Retained::into_super(submit_button),
        }
    }

    /// Cabeçalho das telas de consulta (Histórico e Catálogo): título, resumo e, à direita,
    /// os botões (o último da lista fica mais à direita), sobre `surface` com `border-b`.
    fn build_screen_header(
        &self,
        mtm: MainThreadMarker,
        width: f64,
        title: &str,
        buttons: &[&theme::Button],
    ) -> (Retained<NSBox>, Retained<NSTextField>) {
        let header = make_custom_box(
            mtm,
            NSRect::new(NSPoint::ZERO, NSSize::new(width, SCREEN_HEADER_HEIGHT)),
            &theme::SURFACE.color(),
            0.0,
        );
        let pad = theme::SPACE_6;
        let text_width = (width - 2.0 * pad - SCREEN_HEADER_BUTTONS_WIDTH).max(200.0);
        let mut column = Column::new(pad, text_width, SCREEN_HEADER_HEIGHT - theme::SPACE_3);
        let title_label = make_label(
            mtm,
            title,
            column.take(Type::Title.line_height(), theme::SPACE_1),
            Type::Title,
            theme::TEXT_PRIMARY,
        );
        title_label.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        header.addSubview(&title_label);
        let summary_label = make_label(
            mtm,
            "",
            column.take(Type::Body.line_height(), 0.0),
            Type::Body,
            theme::TEXT_SECONDARY,
        );
        summary_label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        summary_label.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        header.addSubview(&summary_label);

        let ordered: Vec<&theme::Button> = buttons.iter().rev().copied().collect();
        place_buttons_right(
            &ordered,
            width - pad,
            ((SCREEN_HEADER_HEIGHT - theme::CONTROL_HEIGHT) / 2.0).round(),
        );
        for button in buttons {
            button.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
            header.addSubview(button);
        }
        let rule = make_hairline(
            mtm,
            NSRect::new(NSPoint::ZERO, NSSize::new(width, theme::BORDER_WIDTH)),
        );
        rule.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        header.addSubview(&rule);
        (header, summary_label)
    }

    fn build_history_panel(&self, mtm: MainThreadMarker, bounds: NSRect) -> HistoryControls {
        let overlay = NSView::initWithFrame(NSView::alloc(mtm), bounds);
        overlay.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        overlay.setWantsLayer(true);

        let w = bounds.size.width.max(400.0);
        let h = bounds.size.height.max(300.0);
        let pad = theme::SPACE_6;

        let reevaluate_button = self.make_button(
            mtm,
            "Reavaliar sessões",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(reevaluateSessionsNow:),
            -1,
        );
        reevaluate_button.setToolTip(Some(ns_string!(
            "Verificar saúde e conectividade de todas as sessões ativas"
        )));
        let close_button = self.make_button(
            mtm,
            "Voltar ao jogo",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(closeHistoryPanel:),
            -1,
        );
        close_button.setKeyEquivalent(ns_string!("\u{1b}"));
        let (header_bar, summary_label) = self.build_screen_header(
            mtm,
            w,
            "Histórico e estado das sessões",
            &[&reevaluate_button, &close_button],
        );
        header_bar.setFrameOrigin(NSPoint::new(0.0, h - SCREEN_HEADER_HEIGHT));
        header_bar.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin,
        );
        summary_label.setStringValue(ns_string!(
            "0 ativas · 0 reconectando · 0 atenção necessária"
        ));
        overlay.addSubview(&header_bar);

        let (notification_banner, notification_label) = make_notice(
            mtm,
            NSRect::new(
                NSPoint::new(
                    pad,
                    h - SCREEN_HEADER_HEIGHT - theme::SPACE_4 - NOTICE_HEIGHT,
                ),
                NSSize::new((w - 2.0 * pad).max(200.0), NOTICE_HEIGHT),
            ),
            Tone::Neutral,
        );
        notification_label.setStringValue(ns_string!("Notificações do macOS: inicializando..."));
        notification_label.setFont(Some(&Type::Caption.font()));
        notification_banner.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin,
        );
        overlay.addSubview(&notification_banner);

        let scroll_h = (h - SCREEN_HEADER_HEIGHT - NOTICE_HEIGHT - 2.0 * theme::SPACE_4).max(120.0);
        let scroll_view = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, scroll_h)),
        );
        scroll_view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        scroll_view.setBorderType(NSBorderType::NoBorder);
        scroll_view.setHasVerticalScroller(true);
        scroll_view.setDrawsBackground(false);
        overlay.addSubview(&scroll_view);

        HistoryControls {
            overlay,
            header_bar: Retained::into_super(header_bar),
            summary_label,
            reevaluate_button: Retained::into_super(reevaluate_button),
            close_button: Retained::into_super(close_button),
            notification_banner,
            notification_label,
            scroll_view,
        }
    }

    fn build_activation_panel(&self, mtm: MainThreadMarker, bounds: NSRect) -> ActivationControls {
        let overlay = NSView::initWithFrame(NSView::alloc(mtm), bounds);
        overlay.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );

        let card = make_card(
            mtm,
            centered_card_rect(bounds, ACTIVATION_CARD_WIDTH, ACTIVATION_CARD_HEIGHT),
            theme::RADIUS_XL,
        );
        let pad = theme::SPACE_6;
        let mut column = Column::new(
            pad,
            ACTIVATION_CARD_WIDTH - 2.0 * pad,
            ACTIVATION_CARD_HEIGHT - pad,
        );

        let heading_label = make_label(
            mtm,
            "Vincular este Mac ao Idle Hub",
            column.take(Type::Title.line_height(), theme::SPACE_2),
            Type::Title,
            theme::TEXT_PRIMARY,
        );
        card.addSubview(&heading_label);

        let subtitle_label = make_wrapping_label(
            mtm,
            "No primeiro uso, o Idle Hub abre seu navegador padrão para entrar ou criar sua conta e salvar a credencial localmente nas Chaves do macOS (Keychain). Depois de ativado, seus jogos continuam funcionando mesmo se o servidor do hub estiver indisponível.",
            column.take(4.0 * Type::Body.line_height(), theme::SPACE_4),
            Type::Body,
            theme::TEXT_SECONDARY,
        );
        card.addSubview(&subtitle_label);

        let hub_url_label = make_label(
            mtm,
            "Servidor do Idle Hub",
            column.take(Type::Label.line_height(), theme::SPACE_1),
            Type::Label,
            theme::TEXT_PRIMARY,
        );
        card.addSubview(&hub_url_label);
        let initial_hub_url = self
            .ivars()
            .activation
            .borrow()
            .configured_hub_url()
            .to_string();
        let hub_url_field = make_input_field(
            mtm,
            "https://hub.exemplo.com ou http://127.0.0.1:3000",
            column.take(theme::CONTROL_HEIGHT, theme::SPACE_3),
        );
        hub_url_field.setStringValue(&NSString::from_str(&initial_hub_url));
        card.addSubview(&hub_url_field);

        let device_label = make_label(
            mtm,
            "Nome deste Mac",
            column.take(Type::Label.line_height(), theme::SPACE_1),
            Type::Label,
            theme::TEXT_PRIMARY,
        );
        card.addSubview(&device_label);
        let initial_device_name = self
            .ivars()
            .activation
            .borrow()
            .configured_device_name()
            .to_string();
        let device_name_field = make_input_field(
            mtm,
            "Ex.: MacBook Pro de Trabalho",
            column.take(theme::CONTROL_HEIGHT, theme::SPACE_4),
        );
        device_name_field.setStringValue(&NSString::from_str(&initial_device_name));
        card.addSubview(&device_name_field);

        let (status_box, status_label) = make_notice(
            mtm,
            column.take(ACTIVATION_STATUS_HEIGHT, theme::SPACE_4),
            Tone::Info,
        );
        status_box.setHidden(true);
        card.addSubview(&status_box);
        debug_assert!(column.top >= pad + theme::CONTROL_HEIGHT);

        let link_button = self.make_button(
            mtm,
            "Vincular no navegador padrão",
            NSRect::ZERO,
            ButtonStyle::Primary,
            sel!(startDeviceLink:),
            -1,
        );
        link_button.setKeyEquivalent(ns_string!("\r"));
        card.addSubview(&link_button);

        let cancel_button = self.make_button(
            mtm,
            "Cancelar tentativa",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(cancelDeviceLink:),
            -1,
        );
        cancel_button.setKeyEquivalent(ns_string!("\u{1b}"));
        cancel_button.setHidden(true);
        card.addSubview(&cancel_button);
        // Os títulos mudam com o estado: as larguras cabem o mais longo de cada botão.
        link_button.setTitle(ns_string!("Vincular novamente no navegador"));
        place_buttons_right(
            &[&link_button, &cancel_button],
            ACTIVATION_CARD_WIDTH - pad,
            pad,
        );
        link_button.setTitle(ns_string!("Vincular no navegador padrão"));

        unsafe {
            hub_url_field.setNextKeyView(Some(&device_name_field));
            device_name_field.setNextKeyView(Some(&cancel_button));
            cancel_button.setNextKeyView(Some(&link_button));
            link_button.setNextKeyView(Some(&hub_url_field));
        }

        overlay.addSubview(&card);

        ActivationControls {
            overlay,
            card,
            heading_label,
            subtitle_label,
            hub_url_field,
            device_name_field,
            status_box,
            status_label,
            link_button: Retained::into_super(link_button),
            cancel_button: Retained::into_super(cancel_button),
        }
    }

    fn activation_allows_games(&self) -> bool {
        self.ivars().skip_activation.get() || self.ivars().activation.borrow().allows_game_usage()
    }

    fn stop_link_listener(&self) {
        if let Ok(mut guard) = self.ivars().active_callback_attempt.lock() {
            *guard = None;
        }
        if let Some(mut listener) = self.ivars().link_listener.borrow_mut().take() {
            listener.stop();
        }
    }

    fn open_url_in_default_browser(&self, url_str: &str) -> (Option<String>, bool) {
        let capture_only = self
            .ivars()
            .context
            .borrow()
            .as_ref()
            .is_some_and(|ctx| ctx.config.capture_browser_url_for_testing);
        let ns_url_str = NSString::from_str(url_str);
        let Some(ns_url) = NSURL::URLWithString(&ns_url_str) else {
            return (None, false);
        };
        let ws = NSWorkspace::sharedWorkspace();
        let default_app_path = ws
            .URLForApplicationToOpenURL(&ns_url)
            .and_then(|u| u.path())
            .map(|p| p.to_string());
        let opened = if capture_only {
            self.ivars()
                .captured_browser_urls
                .borrow_mut()
                .push(url_str.to_string());
            true
        } else {
            ws.openURL(&ns_url)
        };
        (default_app_path, opened)
    }

    fn handle_activation_primary_action(&self) {
        let existing_auth_url = {
            let act = self.ivars().activation.borrow();
            match act.state() {
                ActivationState::Linking {
                    authorization_url, ..
                } => Some(authorization_url.clone()),
                _ => None,
            }
        };

        if let Some(url) = existing_auth_url {
            let (app_path, opened) = self.open_url_in_default_browser(&url);
            self.ivars()
                .activation
                .borrow_mut()
                .set_browser_launch_info(app_path, url, opened);
            self.sync_activation_ui();
            return;
        }

        let (hub_url, device_name) = match self.ivars().activation_controls.get() {
            Some(controls) => (
                Some(controls.hub_url_field.stringValue().to_string()),
                Some(controls.device_name_field.stringValue().to_string()),
            ),
            None => (None, None),
        };
        self.start_device_link_flow(hub_url, device_name, None);
    }

    fn start_device_link_flow(
        &self,
        hub_url: Option<String>,
        device_name: Option<String>,
        reply_tx: Option<mpsc::Sender<ControlResponse>>,
    ) {
        self.stop_link_listener();

        let (link_event_tx, store, hub_client) = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                if let Some(tx) = reply_tx {
                    let _ = tx.send(ControlResponse::err("RuntimeContext indisponível"));
                }
                return;
            };
            let act = self.ivars().activation.borrow();
            (ctx.link_event_tx.clone(), act.store(), act.hub_client())
        };

        let attempt_id = self.ivars().next_link_attempt_id.get();
        self.ivars().next_link_attempt_id.set(attempt_id + 1);

        let active_attempt_arc = Arc::clone(&self.ivars().active_callback_attempt);
        let cb_event_tx = link_event_tx.clone();
        let cb_hub_client = Arc::clone(&hub_client);
        let cb_store = Arc::clone(&store);

        let listener = match LoopbackCallbackListener::start(move |params| {
            let active = active_attempt_arc.lock().ok().and_then(|g| g.clone());
            let Some((expected_attempt_id, attempt)) = active else {
                return (
                    CallbackHttpReply {
                        status_code: 400,
                        title: "Tentativa encerrada".to_string(),
                        heading: "Nenhuma tentativa de vínculo ativa".to_string(),
                        message:
                            "Esta tentativa de vínculo já foi concluída ou cancelada no aplicativo."
                                .to_string(),
                    },
                    true,
                );
            };
            if expected_attempt_id != attempt_id {
                return (
                    CallbackHttpReply {
                        status_code: 400,
                        title: "Tentativa expirada".to_string(),
                        heading: "Tentativa substituída".to_string(),
                        message: "Uma nova tentativa de vínculo foi iniciada no aplicativo."
                            .to_string(),
                    },
                    true,
                );
            }

            let (reply, ui_result, should_stop) =
                execute_callback_exchange(&attempt, &params, &*cb_hub_client, &*cb_store);
            if let Some(res) = ui_result {
                if let Ok(mut guard) = active_attempt_arc.lock() {
                    if guard.as_ref().is_some_and(|(id, _)| *id == attempt_id) {
                        *guard = None;
                    }
                }
                let _ = cb_event_tx.send(LinkUiEvent::CallbackCompleted {
                    attempt_id,
                    result: res,
                });
                wake_main_thread();
            }
            (reply, should_stop)
        }) {
            Ok(listener) => listener,
            Err(err) => {
                self.ivars()
                    .activation
                    .borrow_mut()
                    .set_last_error(Some(err.clone()));
                self.sync_activation_ui();
                if let Some(tx) = reply_tx {
                    let _ = tx.send(ControlResponse::err(err));
                }
                return;
            }
        };

        let redirect_uri = listener.redirect_uri().to_string();
        let prepared = match self.ivars().activation.borrow().prepare_link_start(
            hub_url.as_deref(),
            device_name.as_deref(),
            &redirect_uri,
        ) {
            Ok(prep) => prep,
            Err(err) => {
                let mut l = listener;
                l.stop();
                self.ivars()
                    .activation
                    .borrow_mut()
                    .set_last_error(Some(err.clone()));
                self.sync_activation_ui();
                if let Some(tx) = reply_tx {
                    let _ = tx.send(ControlResponse::err(err));
                }
                return;
            }
        };

        *self.ivars().link_listener.borrow_mut() = Some(listener);
        self.ivars().activation.borrow_mut().set_last_error(None);
        if let Some(controls) = self.ivars().activation_controls.get() {
            controls.status_box.setHidden(false);
            controls.status_label.setStringValue(ns_string!(
                "Iniciando solicitação de vínculo no servidor do Idle Hub..."
            ));
        }

        let start_req = StartDeviceLinkRequest {
            code_challenge: prepared.pkce.code_challenge.clone(),
            code_challenge_method: "S256".to_string(),
            state: prepared.state.clone(),
            redirect_uri: prepared.redirect_uri.clone(),
            device_name: prepared.device_name.clone(),
        };
        let hub_url_clone = prepared.hub_url.clone();

        thread::Builder::new()
            .name("idle-hub-link-start".into())
            .spawn(move || {
                let result = hub_client.start_device_link(&hub_url_clone, &start_req);
                let _ = link_event_tx.send(LinkUiEvent::LinkStarted {
                    attempt_id,
                    prepared,
                    result,
                    reply_tx,
                });
                wake_main_thread();
            })
            .ok();
    }

    fn cancel_device_link_flow(&self) {
        self.stop_link_listener();
        self.ivars().activation.borrow_mut().cancel_link();
        self.sync_activation_ui();
        self.rebuild_sidebar();
        self.relayout_views();
        self.rebuild_status_menu();
        self.update_window_title();
    }

    fn spawn_verify_device_link(&self, reply_tx: Option<mpsc::Sender<ControlResponse>>) {
        let (link_event_tx, store, hub_client) = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                if let Some(tx) = reply_tx {
                    let _ = tx.send(ControlResponse::err("RuntimeContext indisponível"));
                }
                return;
            };
            let act = self.ivars().activation.borrow();
            (ctx.link_event_tx.clone(), act.store(), act.hub_client())
        };

        let credential = match store.load() {
            Ok(Some(cred)) => cred,
            Ok(None) => {
                if let Some(tx) = reply_tx {
                    let _ = tx.send(ControlResponse::ok(self.build_status_json()));
                }
                return;
            }
            Err(err) => {
                self.ivars()
                    .activation
                    .borrow_mut()
                    .set_last_error(Some(err.to_string()));
                self.sync_activation_ui();
                if let Some(tx) = reply_tx {
                    let _ = tx.send(ControlResponse::err(err.to_string()));
                }
                return;
            }
        };

        thread::Builder::new()
            .name("idle-hub-link-verify".into())
            .spawn(move || {
                let outcome =
                    hub_client.check_device_status(&credential.hub_url, &credential.device_token);
                let _ = link_event_tx.send(LinkUiEvent::VerificationCompleted {
                    credential,
                    outcome,
                    reply_tx,
                });
                wake_main_thread();
            })
            .ok();
    }

    fn spawn_unlink_device(&self, reply_tx: Option<mpsc::Sender<ControlResponse>>) {
        self.stop_link_listener();

        let (link_event_tx, store, hub_client) = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                if let Some(tx) = reply_tx {
                    let _ = tx.send(ControlResponse::err("RuntimeContext indisponível"));
                }
                return;
            };
            let act = self.ivars().activation.borrow();
            (ctx.link_event_tx.clone(), act.store(), act.hub_client())
        };

        thread::Builder::new()
            .name("idle-hub-link-unlink".into())
            .spawn(move || {
                if let Ok(Some(cred)) = store.load() {
                    let _ = hub_client.revoke_self_device(&cred.hub_url, &cred.device_token);
                }
                let result = store.delete().map_err(|err| {
                    format!("Falha ao remover credencial das Chaves do macOS: {err}")
                });
                let _ = link_event_tx.send(LinkUiEvent::UnlinkCompleted { result, reply_tx });
                wake_main_thread();
            })
            .ok();
    }

    fn drain_link_events(&self) {
        let pending = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            let mut items = Vec::new();
            while let Ok(ev) = ctx.link_event_rx.try_recv() {
                items.push(ev);
            }
            items
        };

        for event in pending {
            self.handle_link_ui_event(event);
        }
    }

    fn handle_link_ui_event(&self, event: LinkUiEvent) {
        if self.ivars().is_terminating.get() {
            return;
        }
        match event {
            LinkUiEvent::LoginAuthCompleted { request_id, result } => {
                self.handle_login_auth_completed(request_id, result);
            }
            LinkUiEvent::ClearCopiedPassword { change_count } => {
                let pasteboard = NSPasteboard::generalPasteboard();
                if pasteboard.changeCount() == change_count {
                    pasteboard.clearContents();
                }
            }
            LinkUiEvent::FocusAccountFromNotification { account_id } => {
                self.apply_window_state(WindowState::Visible);
                let _ = self.select_or_activate_account(account_id);
            }
            LinkUiEvent::LiveStatusChecked { results } => self.handle_live_status(results),
            LinkUiEvent::UpdateChecked { result, manual } => {
                self.handle_update_check_result(result, manual);
            }
            LinkUiEvent::UpdateDownloadProgress { downloaded, total } => {
                {
                    let mut st = self.ivars().update_state.borrow_mut();
                    st.downloaded_bytes = downloaded;
                    st.total_bytes = total;
                }
                self.sync_update_sheet();
            }
            LinkUiEvent::UpdateDownloadFinished { result } => {
                self.handle_update_download_finished(result);
            }
            LinkUiEvent::LinkStarted {
                attempt_id,
                prepared,
                result,
                reply_tx,
            } => {
                if attempt_id + 1 != self.ivars().next_link_attempt_id.get() {
                    if let Some(tx) = reply_tx {
                        let _ = tx.send(ControlResponse::err(
                            "Tentativa de vínculo substituída ou cancelada.",
                        ));
                    }
                    return;
                }
                match result {
                    Ok(start_resp) => {
                        let applied = self
                            .ivars()
                            .activation
                            .borrow_mut()
                            .apply_started_link(&prepared, start_resp);
                        match applied {
                            Ok(attempt) => {
                                let auth_url = attempt.authorization_url.clone();
                                if let Ok(mut guard) = self.ivars().active_callback_attempt.lock() {
                                    *guard = Some((attempt_id, attempt));
                                }
                                let (browser_path, opened) =
                                    self.open_url_in_default_browser(&auth_url);
                                self.ivars()
                                    .activation
                                    .borrow_mut()
                                    .set_browser_launch_info(browser_path, auth_url, opened);
                                if !opened {
                                    self.ivars().activation.borrow_mut().set_last_error(Some(
                                    "Não foi possível abrir o navegador padrão automaticamente."
                                        .to_string(),
                                ));
                                }
                                self.sync_activation_ui();
                                self.rebuild_sidebar();
                                self.relayout_views();
                                self.rebuild_status_menu();
                                self.update_window_title();
                                if let Some(tx) = reply_tx {
                                    let _ = tx.send(ControlResponse::ok(self.build_status_json()));
                                }
                            }
                            Err(err) => {
                                self.stop_link_listener();
                                self.sync_activation_ui();
                                if let Some(tx) = reply_tx {
                                    let _ = tx.send(ControlResponse::err(err));
                                }
                            }
                        }
                    }
                    Err(err) => {
                        self.stop_link_listener();
                        let msg = err.to_string();
                        self.ivars()
                            .activation
                            .borrow_mut()
                            .set_last_error(Some(msg.clone()));
                        self.sync_activation_ui();
                        if let Some(tx) = reply_tx {
                            let _ = tx.send(ControlResponse::err(msg));
                        }
                    }
                }
            }
            LinkUiEvent::CallbackCompleted { attempt_id, result } => {
                if attempt_id + 1 != self.ivars().next_link_attempt_id.get() {
                    return;
                }
                self.stop_link_listener();
                match result {
                    Ok(credential) => {
                        self.ivars()
                            .activation
                            .borrow_mut()
                            .apply_completed_credential(credential);
                        self.restore_active_webviews_after_activation();
                        self.sync_activation_ui();
                        self.sync_activity_assertion();
                        self.sync_view_mode_controls();
                        self.rebuild_sidebar();
                        self.relayout_views();
                        self.rebuild_status_menu();
                        self.update_window_title();
                        if self.ivars().window_state.get() == WindowState::Visible {
                            self.apply_window_state(WindowState::Visible);
                        }
                    }
                    Err(msg) => {
                        self.ivars()
                            .activation
                            .borrow_mut()
                            .apply_link_attempt_failure(msg);
                        self.sync_activation_ui();
                        self.rebuild_sidebar();
                        self.relayout_views();
                        self.rebuild_status_menu();
                        self.update_window_title();
                    }
                }
            }
            LinkUiEvent::VerificationCompleted {
                credential,
                outcome,
                reply_tx,
            } => {
                let new_state = self
                    .ivars()
                    .activation
                    .borrow_mut()
                    .apply_verification_result(credential, outcome);
                if new_state.is_revoked() {
                    self.ivars().overlay.set(MainOverlay::None);
                }
                self.sync_activation_ui();
                self.rebuild_sidebar();
                self.relayout_views();
                self.rebuild_status_menu();
                self.update_window_title();
                if new_state.is_revoked() {
                    self.focus_active_surface();
                }
                if let Some(tx) = reply_tx {
                    let _ = tx.send(ControlResponse::ok(self.build_status_json()));
                }
            }
            LinkUiEvent::CatalogFetched { result } => self.apply_catalog_fetch(result),
            LinkUiEvent::UnlinkCompleted { result, reply_tx } => match result {
                Ok(()) => {
                    // Encerra WebViews ativas em RAM mantendo os perfis salvos no SQLite.
                    let ids: Vec<Uuid> = self.ivars().webviews.borrow().keys().copied().collect();
                    for id in ids {
                        self.destroy_webview(id);
                    }
                    self.ivars().activation.borrow_mut().apply_unlinked();
                    self.ivars().overlay.set(MainOverlay::None);
                    self.sync_activation_ui();
                    self.sync_activity_assertion();
                    self.rebuild_sidebar();
                    self.relayout_views();
                    self.rebuild_status_menu();
                    self.update_window_title();
                    self.focus_active_surface();
                    if let Some(tx) = reply_tx {
                        let _ = tx.send(ControlResponse::ok(self.build_status_json()));
                    }
                }
                Err(err) => {
                    self.ivars()
                        .activation
                        .borrow_mut()
                        .set_last_error(Some(err.clone()));
                    self.sync_activation_ui();
                    if let Some(tx) = reply_tx {
                        let _ = tx.send(ControlResponse::err(err));
                    }
                }
            },
        }
    }

    fn restore_active_webviews_after_activation(&self) {
        let mtm = MainThreadMarker::from(self);
        let (active_accounts, group_names, policy, has_selected) = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            let groups = ctx.hub.sidebar_groups().unwrap_or_default();
            let group_names: HashMap<Uuid, String> = groups
                .iter()
                .map(|g| (g.group.id, g.group.name.clone()))
                .collect();
            let active = ctx.hub.active_accounts().unwrap_or_default();
            (
                active,
                group_names,
                ctx.config.scheduling_policy,
                ctx.hub.selected_account_id().is_some(),
            )
        };

        for account in &active_accounts {
            let game_name = group_names
                .get(&account.group_id)
                .map(String::as_str)
                .unwrap_or("Jogo");
            self.create_webview_for_account(mtm, account, game_name, policy);
        }
        self.ivars().overlay.set(if has_selected {
            MainOverlay::None
        } else {
            MainOverlay::NewTab
        });
    }

    fn sync_activation_ui(&self) {
        let snap = self.ivars().activation.borrow().snapshot();

        if let Some(controls) = self.ivars().activation_controls.get() {
            match snap.state.as_str() {
                "revoked" => {
                    controls
                        .heading_label
                        .setStringValue(ns_string!("Vínculo deste Mac revogado"));
                    controls.subtitle_label.setStringValue(ns_string!(
                        "O servidor do Idle Hub informou explicitamente que o vínculo deste Mac foi revogado na sua conta. Vincule este dispositivo novamente pelo navegador padrão para continuar."
                    ));
                    controls
                        .link_button
                        .setTitle(ns_string!("Vincular novamente no navegador"));
                    controls.cancel_button.setHidden(true);
                    controls.hub_url_field.setEditable(true);
                    controls.device_name_field.setEditable(true);

                    let mut msg = snap.revoked_reason.clone().unwrap_or_else(|| {
                        "O vínculo deste Mac foi revogado na sua conta.".to_string()
                    });
                    if let Some(ref ts) = snap.revoked_at {
                        msg.push_str(&format!("\nRevogado em: {ts}"));
                    }
                    theme::style_notice(&controls.status_box, &controls.status_label, Tone::Danger);
                    controls
                        .status_label
                        .setStringValue(&NSString::from_str(&msg));
                    controls.status_box.setHidden(false);
                }
                "linking" => {
                    controls
                        .heading_label
                        .setStringValue(ns_string!("Conclua o vínculo no navegador padrão"));
                    controls.subtitle_label.setStringValue(ns_string!(
                        "Abrimos seu navegador padrão para entrar ou criar conta e autorizar este Mac. Assim que você aprovar, a credencial será salva automaticamente nas Chaves do macOS."
                    ));
                    controls
                        .link_button
                        .setTitle(ns_string!("Abrir navegador novamente"));
                    controls.cancel_button.setHidden(false);
                    controls.hub_url_field.setEditable(false);
                    controls.device_name_field.setEditable(false);

                    let msg = if let Some(ref err) = snap.last_error {
                        err.clone()
                    } else {
                        format!(
                            "Aguardando aprovação no navegador padrão...\nRetorno local seguro: {}",
                            snap.pending_redirect_uri.as_deref().unwrap_or("127.0.0.1")
                        )
                    };
                    theme::style_notice(&controls.status_box, &controls.status_label, Tone::Info);
                    controls
                        .status_label
                        .setStringValue(&NSString::from_str(&msg));
                    controls.status_box.setHidden(false);
                }
                _ => {
                    controls
                        .heading_label
                        .setStringValue(ns_string!("Vincular este Mac ao Idle Hub"));
                    controls.subtitle_label.setStringValue(ns_string!(
                        "No primeiro uso, o Idle Hub abre seu navegador padrão para entrar ou criar sua conta e salvar a credencial localmente nas Chaves do macOS (Keychain). Depois de ativado, seus jogos continuam funcionando mesmo se o servidor do hub estiver indisponível."
                    ));
                    controls
                        .link_button
                        .setTitle(ns_string!("Vincular no navegador padrão"));
                    controls.cancel_button.setHidden(true);
                    controls.hub_url_field.setEditable(true);
                    controls.device_name_field.setEditable(true);

                    if let Some(ref err) = snap.last_error {
                        theme::style_notice(
                            &controls.status_box,
                            &controls.status_label,
                            Tone::Danger,
                        );
                        controls
                            .status_label
                            .setStringValue(&NSString::from_str(err));
                        controls.status_box.setHidden(false);
                    } else {
                        controls.status_box.setHidden(true);
                    }
                }
            }
        }

        if let Some(sidebar) = self.ivars().sidebar_controls.get() {
            match snap.state.as_str() {
                "linked_verified" => {
                    let email = snap.user_email.as_deref().unwrap_or("Conta vinculada");
                    let text = format!("✓ {email}");
                    sidebar
                        .account_status_label
                        .setStringValue(&NSString::from_str(&text));
                    sidebar
                        .account_status_label
                        .setTextColor(Some(&Tone::Success.text().color()));
                    sidebar
                        .account_status_label
                        .setToolTip(Some(&NSString::from_str(&format!(
                            "Mac vinculado ({}) · credencial salva nas Chaves do macOS",
                            snap.device_name
                        ))));
                    sidebar
                        .verify_link_button
                        .setAccessibilityLabel(Some(ns_string!("Verificar hub")));
                    sidebar.verify_link_button.setHidden(false);
                    sidebar.unlink_button.setHidden(false);
                }
                "linked_offline" => {
                    let email = snap.user_email.as_deref().unwrap_or("Ativado");
                    let text = format!("◐ {email} · Modo local");
                    sidebar
                        .account_status_label
                        .setStringValue(&NSString::from_str(&text));
                    sidebar
                        .account_status_label
                        .setTextColor(Some(&Tone::Warning.text().color()));
                    let tip = format!(
                        "Servidor do Idle Hub indisponível ({}). Seus jogos continuam funcionando normalmente usando a credencial local no Keychain.",
                        snap.unavailable_reason.as_deref().unwrap_or("sem conexão")
                    );
                    sidebar
                        .account_status_label
                        .setToolTip(Some(&NSString::from_str(&tip)));
                    sidebar
                        .verify_link_button
                        .setAccessibilityLabel(Some(ns_string!("Reconectar hub")));
                    sidebar.verify_link_button.setHidden(false);
                    sidebar.unlink_button.setHidden(false);
                }
                "revoked" => {
                    sidebar
                        .account_status_label
                        .setStringValue(ns_string!("⚠ Vínculo revogado"));
                    sidebar
                        .account_status_label
                        .setTextColor(Some(&Tone::Danger.text().color()));
                    sidebar.verify_link_button.setHidden(true);
                    sidebar.unlink_button.setHidden(true);
                }
                _ => {
                    let text = if self.ivars().skip_activation.get() {
                        "● Modo local de teste"
                    } else if snap.state == "linking" {
                        "◔ Vinculando no navegador..."
                    } else {
                        "○ Mac não vinculado"
                    };
                    sidebar
                        .account_status_label
                        .setStringValue(&NSString::from_str(text));
                    sidebar
                        .account_status_label
                        .setTextColor(Some(&theme::TEXT_SECONDARY.color()));
                    sidebar.verify_link_button.setHidden(true);
                    sidebar.unlink_button.setHidden(true);
                }
            }
        }
    }

    fn invalidate_chrome(&self) {
        if let Some(root) = self
            .ivars()
            .window
            .get()
            .and_then(|window| window.contentView())
        {
            theme::invalidate_controls(&root);
        }
    }

    fn account_display_name(&self, account_id: Uuid) -> Option<String> {
        let guard = self.ivars().context.borrow();
        let ctx = guard.as_ref()?;
        ctx.hub
            .find_account(account_id)
            .ok()
            .flatten()
            .map(|a| a.account_name)
    }

    pub(super) fn apply_design_theme_to_ui(&self) {
        let active_theme = self.current_app_settings().design_theme;
        theme::set_active_design_theme(active_theme);

        fn refresh_header_surface(header: &NSView) {
            if let Some(bx) = header.downcast_ref::<NSBox>() {
                bx.setFillColor(&theme::SURFACE.color());
            }
            for sub in header.subviews().to_vec() {
                if let Some(rule) = sub.downcast_ref::<NSBox>() {
                    if rule.frame().size.height <= 2.5 {
                        rule.setFillColor(&theme::BORDER.border());
                    }
                } else if let Some(label) = sub.downcast_ref::<NSTextField>() {
                    let is_title = label
                        .font()
                        .is_some_and(|f| f.pointSize() >= theme::TEXT_LG);
                    if is_title {
                        label.setFont(Some(&Type::Title.font()));
                        label.setTextColor(Some(&theme::TEXT_PRIMARY.color()));
                    } else {
                        label.setFont(Some(&Type::Body.font()));
                        label.setTextColor(Some(&theme::TEXT_SECONDARY.color()));
                    }
                }
            }
        }

        if let Some(window) = self.ivars().window.get() {
            window.setBackgroundColor(Some(&theme::BACKGROUND.color()));
        }
        self.refresh_chrome_theme();

        if let Some(tiles) = self.ivars().grid_tiles.get() {
            for tile in tiles {
                tile.divider.setFillColor(&theme::BORDER.border());
            }
        }
        if let Some(backdrop) = self.ivars().grid_backdrop.get() {
            backdrop.setFillColor(&theme::BACKGROUND.color());
        }
        if let Some(settings_ctrl) = self.ivars().settings_controls.get() {
            refresh_header_surface(&settings_ctrl.header_bar);
            settings_ctrl
                .scroll_view
                .setBackgroundColor(&theme::BACKGROUND.color());
        }
        if let Some(history_ctrl) = self.ivars().history_controls.get() {
            refresh_header_surface(&history_ctrl.header_bar);
            theme::style_notice(
                &history_ctrl.notification_banner,
                &history_ctrl.notification_label,
                Tone::Neutral,
            );
            history_ctrl
                .notification_label
                .setFont(Some(&Type::Caption.font()));
        }
        if let Some(catalog_ctrl) = self.ivars().catalog_controls.get() {
            refresh_header_surface(&catalog_ctrl.header_bar);
        }
        if let Some(live_ctrl) = self.ivars().live_panel_controls.get() {
            for sub in live_ctrl.panel.subviews().to_vec() {
                if let Some(header_box) = sub.downcast_ref::<NSBox>() {
                    header_box.setFillColor(&theme::SURFACE.color());
                }
            }
            live_ctrl.title_label.setFont(Some(&Type::Heading.font()));
            live_ctrl
                .title_label
                .setTextColor(Some(&theme::TEXT_PRIMARY.color()));
            theme::style_text_field(&live_ctrl.url_field);
            live_ctrl.status_label.setFont(Some(&Type::Caption.font()));
            live_ctrl
                .placeholder_label
                .setFont(Some(&Type::Body.font()));
            live_ctrl
                .placeholder_label
                .setTextColor(Some(&theme::TEXT_SECONDARY.color()));
        }
        if let Some(new_tab) = self.ivars().new_tab_controls.get() {
            theme::style_card(&new_tab.card, theme::RADIUS_XL);
            theme::style_text_field(&new_tab.url_field);
            theme::style_text_field(&new_tab.game_name_field);
            theme::style_text_field(&new_tab.account_name_field);
            theme::style_notice(&new_tab.error_box, &new_tab.error_label, Tone::Danger);
        }
        if let Some(activation) = self.ivars().activation_controls.get() {
            theme::style_card(&activation.card, theme::RADIUS_XL);
        }
        if let Some(login) = self.ivars().login_controls.get() {
            theme::style_card(&login.card, theme::RADIUS_XL);
            theme::style_text_field(&login.username_field);
            theme::style_text_field(&login.password_field);
            theme::style_text_field(&login.note_field);
        }
        if let Some(sheet) = self.ivars().update_sheet.get() {
            sheet
                .window
                .setBackgroundColor(Some(&theme::BACKGROUND.color()));
            sheet
                .notes_scroll
                .setBackgroundColor(&theme::SURFACE.color());
            sheet.title_label.setFont(Some(&Type::Title.font()));
            sheet.subtitle_label.setFont(Some(&Type::Body.font()));
        }

        self.rebuild_sidebar();
        self.sync_top_bar();
        self.sync_all_popout_headers();
        self.rebuild_history_panel();
        self.rebuild_catalog_panel();
        if self.ivars().overlay.get() == MainOverlay::Settings {
            self.rebuild_settings_panel();
        }
        self.relayout_views();
        if let Some(root) = self
            .ivars()
            .window
            .get()
            .and_then(|window| window.contentView())
        {
            theme::invalidate_subtree(&root);
        }
        self.sync_pokeafk_theme();
    }

    fn make_chrome_button(
        &self,
        mtm: MainThreadMarker,
        title: &str,
        frame: NSRect,
        style: ButtonStyle,
        action: objc2::runtime::Sel,
        tag: isize,
    ) -> Retained<theme::Button> {
        let button = theme::Button::new(mtm, frame, style);
        button.setTitle(&NSString::from_str(title));
        button.setFont(Some(&theme::font(theme::TEXT_SM, theme::Weight::Medium)));
        button.setTag(tag);
        unsafe {
            button.setTarget(Some(self));
            button.setAction(Some(action));
        }
        button
    }

    /// Botão de texto das telas na variante pedida (`theme::Button::text`).
    fn make_button(
        &self,
        mtm: MainThreadMarker,
        title: &str,
        frame: NSRect,
        style: ButtonStyle,
        action: objc2::runtime::Sel,
        tag: isize,
    ) -> Retained<theme::Button> {
        let button = theme::Button::text(mtm, title, frame, style);
        button.setTag(tag);
        unsafe {
            button.setTarget(Some(self));
            button.setAction(Some(action));
        }
        button
    }

    fn create_webview_for_account(
        &self,
        mtm: MainThreadMarker,
        account: &AccountProfile,
        game_name: &str,
        policy: SchedulingPolicy,
    ) {
        self.ivars()
            .recovery
            .borrow_mut()
            .register_active_session(account, game_name, unix_now());

        if self.ivars().webviews.borrow().contains_key(&account.id) {
            return;
        }
        let Some(container) = self.ivars().game_container.get() else {
            return;
        };

        let ns_uuid = nsuuid_from_uuid(account.data_store_uuid);
        let data_store = unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&ns_uuid, mtm) };
        let wk_config = unsafe { WKWebViewConfiguration::new(mtm) };
        let group_key = self.group_key_for_account(account.id).unwrap_or_default();
        let script_message_handler = GameScriptMessageHandler::new(mtm, self, account.id);
        let (user_content_controller, registered_script_handlers) = self
            .configure_game_user_content_controller(
                mtm,
                account,
                &group_key,
                &script_message_handler,
            );
        unsafe {
            wk_config
                .setApplicationNameForUserAgent(Some(ns_string!("Version/18.3 Safari/605.1.15")));
            wk_config.setUserContentController(&user_content_controller);
            wk_config.setWebsiteDataStore(&data_store);
            let prefs = wk_config.preferences();
            prefs.setJavaScriptCanOpenWindowsAutomatically(true);
            prefs.setInactiveSchedulingPolicy(to_wk_scheduling_policy(policy));
        }

        let extension_controller =
            self.attach_account_extensions(mtm, account, &wk_config, &data_store);

        let webview = GameWebView::create(mtm, container.bounds(), &wk_config);
        unsafe {
            webview.setNavigationDelegate(Some(ProtocolObject::from_ref(self)));
            webview.setUIDelegate(Some(ProtocolObject::from_ref(self)));
            webview.setPageZoom(zoom_factor(account.zoom_percent));
        }
        let settings = self.current_app_settings();
        apply_webview_mute(
            &webview,
            settings.is_account_effectively_muted(account.is_muted),
        );
        webview.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
        webview.setHidden(true);
        container.addSubview(&webview);

        let instance_id = self.ivars().next_webview_instance_id.get();
        self.ivars().next_webview_instance_id.set(instance_id + 1);
        self.ivars()
            .last_heartbeat_ok_at
            .borrow_mut()
            .insert(account.id, unix_now());

        let webview_for_load = webview.clone();
        self.ivars().webviews.borrow_mut().insert(
            account.id,
            ActiveWebView {
                instance_id,
                account_id: account.id,
                data_store_uuid: account.data_store_uuid,
                url: account.url.clone(),
                data_store,
                user_content_controller,
                _script_message_handler: script_message_handler,
                registered_script_handlers,
                webview,
            },
        );

        let ns_url_str = NSString::from_str(&account.url);
        if let Some(ns_url) = NSURL::URLWithString(&ns_url_str) {
            let request = NSURLRequest::requestWithURL(&ns_url);
            match extension_controller {
                Some(controller) => self.load_game_after_extensions(
                    mtm,
                    account.id,
                    controller,
                    webview_for_load,
                    request,
                ),
                None => {
                    let _ = unsafe { webview_for_load.loadRequest(&request) };
                }
            }
        }
        self.mark_memory_dirty(None);
    }

    fn destroy_webview(&self, account_id: Uuid) {
        self.cancel_retry_timer(account_id);
        self.reattach_popout_account(account_id);
        self.ivars()
            .last_heartbeat_ok_at
            .borrow_mut()
            .remove(&account_id);
        if let Some(active) = self.ivars().webviews.borrow_mut().remove(&account_id) {
            cleanup_webview_script_handlers(&active);
            unsafe {
                active.webview.setNavigationDelegate(None);
                active.webview.setUIDelegate(None);
                active.webview.stopLoading();
            }
            active.webview.setHidden(true);
            active.webview.removeFromSuperview();
        }
        if !self.ivars().is_terminating.get() {
            self.reconcile_input_sync();
        }
        self.mark_memory_dirty(Some(account_id));
    }

    fn teardown_all_sessions(&self) -> usize {
        if self.ivars().is_terminating.replace(true) {
            return self.ivars().last_shutdown_closed_webviews.get();
        }

        self.stop_link_listener();
        self.stop_heartbeat_timer();
        self.cancel_all_retry_timers();
        self.stop_memory_sampling();
        self.ivars()
            .input_sync
            .borrow_mut()
            .deactivate("Encerrando o Idle Hub.");
        self.close_update_sheet();
        self.reattach_all_popout_windows();
        self.close_hunt_monitor();
        self.release_panel_webview();
        self.teardown_pokeafk_engine();
        self.teardown_pokeafk_hub();
        let _ = self.ivars().recovery.borrow_mut().on_app_shutdown();

        if self
            .ivars()
            .workspace_wake_observer_installed
            .replace(false)
        {
            let ws_center = NSWorkspace::sharedWorkspace().notificationCenter();
            unsafe {
                ws_center.removeObserver(self);
            }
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
            cleanup_webview_script_handlers(&active);
            // Mantém o WKWebsiteDataStore vivo até NSApplicationWillTerminateNotification
            // para que o WebKit.Networking conclua o flush de cookies em disco antes do exit(0).
            stores.push(active.data_store);
            unsafe {
                active.webview.setNavigationDelegate(None);
                active.webview.setUIDelegate(None);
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

    fn account_id_for_webview(&self, web_view: &WKWebView) -> Option<Uuid> {
        let target_ptr: *const WKWebView = web_view;
        self.ivars()
            .webviews
            .borrow()
            .iter()
            .find(|(_, entry)| std::ptr::eq(&*entry.webview as *const WKWebView, target_ptr))
            .map(|(id, _)| *id)
    }

    fn handle_webview_navigation_error(
        &self,
        account_id: Uuid,
        failure_kind: FailureKind,
        error: &NSError,
    ) {
        let domain = error.domain().to_string();
        let code = error.code() as i64;
        let desc = error.localizedDescription().to_string();
        match classify_wk_navigation_error(&domain, code, &desc) {
            NavigationErrorClass::Ignored => {}
            NavigationErrorClass::Recoverable(summary) => {
                let actions = self.ivars().recovery.borrow_mut().on_recoverable_failure(
                    account_id,
                    failure_kind,
                    summary,
                    unix_now(),
                );
                self.execute_recovery_actions(actions);
            }
        }
    }

    fn handle_webview_did_finish(&self, account_id: Uuid, web_view: &WKWebView) {
        // Uma navegação pode ter trocado o processo da aba.
        self.mark_memory_dirty(None);
        let now = unix_now();
        self.ivars()
            .last_heartbeat_ok_at
            .borrow_mut()
            .insert(account_id, now);
        self.ivars()
            .recovery
            .borrow_mut()
            .on_heartbeat_ok(account_id, now);

        // Reaplica zoom e mute persistidos após recarregamento ou navegação.
        let (zoom_pct, effective_mute) = {
            let guard = self.ivars().context.borrow();
            match guard.as_ref() {
                Some(ctx) => {
                    let acc = ctx.hub.find_account(account_id).ok().flatten();
                    let zoom = acc
                        .as_ref()
                        .map(|a| a.zoom_percent)
                        .unwrap_or(DEFAULT_ZOOM_PERCENT);
                    let muted = ctx
                        .hub
                        .settings()
                        .is_account_effectively_muted(acc.is_some_and(|a| a.is_muted));
                    (zoom, muted)
                }
                None => (DEFAULT_ZOOM_PERCENT, false),
            }
        };
        unsafe {
            web_view.setPageZoom(zoom_factor(zoom_pct));
        }
        apply_webview_mute(web_view, effective_mute);

        // Restaura papel da sincronização de controles se a página foi recarregada durante sync.
        let (sync_role, blocked_terms) = {
            let sync = self.ivars().input_sync.borrow();
            (sync.role_for(account_id), sync.safety_blocked_terms.clone())
        };
        evaluate_in_page_world(web_view, &build_set_role_js(sync_role, &blocked_terms));

        let http_status = self.ivars().recovery.borrow().last_http_status(account_id);
        let current_url = unsafe {
            web_view
                .URL()
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
        }
        .unwrap_or_default();

        if http_status == Some(401) {
            let actions = self.ivars().recovery.borrow_mut().on_login_required(
                account_id,
                LoginRequiredReason::HttpUnauthorized,
                unix_now(),
            );
            self.execute_recovery_actions(actions);
            return;
        }

        if let Some(code) = http_status {
            if is_recoverable_http_status(code) {
                let actions = self.ivars().recovery.borrow_mut().on_recoverable_failure(
                    account_id,
                    FailureKind::HttpServerError(code),
                    format!("HTTP {code}"),
                    unix_now(),
                );
                self.execute_recovery_actions(actions);
                return;
            }
        }

        self.inspect_page_auth_after_navigation(account_id, web_view, current_url, http_status);
    }

    fn inspect_page_auth_after_navigation(
        &self,
        account_id: Uuid,
        web_view: &WKWebView,
        fallback_url: String,
        http_status: Option<u16>,
    ) {
        let mtm = MainThreadMarker::from(self);
        let world = unsafe { WKContentWorld::defaultClientWorld(mtm) };
        let ns_script = NSString::from_str(AUTH_INSPECT_JS);

        let handler = RcBlock::new(move |result: *mut AnyObject, _error: *mut NSError| {
            let mut snapshot = parse_js_auth_snapshot(result).unwrap_or_else(|| PageAuthSnapshot {
                current_url: fallback_url.clone(),
                http_status,
                ..Default::default()
            });
            if snapshot.current_url.is_empty() {
                snapshot.current_url = fallback_url.clone();
            }
            snapshot.http_status = http_status;

            ACTIVE_DELEGATE.with(|slot| {
                if let Some(delegate) = slot.borrow().as_ref() {
                    if delegate.ivars().is_terminating.get() {
                        return;
                    }
                    let actions = delegate
                        .ivars()
                        .recovery
                        .borrow_mut()
                        .on_navigation_finished(account_id, &snapshot, unix_now());
                    delegate.execute_recovery_actions(actions);
                }
            });
        });

        unsafe {
            web_view.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                &ns_script,
                None,
                &world,
                Some(&handler),
            );
        }
    }

    fn execute_recovery_actions(&self, actions: Vec<RecoveryAction>) {
        if actions.is_empty() {
            return;
        }

        let mut ui_dirty = false;
        for action in actions {
            match action {
                RecoveryAction::ScheduleRetry {
                    account_id,
                    token,
                    delay_ms,
                    ..
                } => {
                    self.schedule_retry_timer(account_id, token, delay_ms);
                    ui_dirty = true;
                }
                RecoveryAction::CancelTimer { account_id } => {
                    self.cancel_retry_timer(account_id);
                    ui_dirty = true;
                }
                RecoveryAction::ReloadSession { account_id, .. } => {
                    self.reload_webview_in_place(account_id);
                    ui_dirty = true;
                }
                RecoveryAction::ReopenSession { account_id } => {
                    self.reopen_webview_cleanly(account_id);
                    ui_dirty = true;
                }
                RecoveryAction::ProbeSessionHealth { account_id } => {
                    self.probe_session_health_on_wake(account_id);
                }
                RecoveryAction::RecordEvent(event) => {
                    if let Some(ctx) = self.ivars().context.borrow().as_ref() {
                        let _ = ctx.hub.record_session_event(&event);
                    }
                    ui_dirty = true;
                }
                RecoveryAction::EmitNotification(request) => {
                    if let Some(notifier) = self.ivars().notifier.borrow_mut().as_mut() {
                        let _ = notifier.dispatch(&request);
                    }
                    ui_dirty = true;
                }
            }
        }

        if ui_dirty && !self.ivars().is_terminating.get() {
            self.refresh_ui_after_recovery_change();
        }
    }

    fn refresh_ui_after_recovery_change(&self) {
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.relayout_views();
        self.sync_all_popout_headers();
        self.rebuild_status_menu();
        self.update_window_title();
        self.rebuild_info_panel();
    }

    fn schedule_retry_timer(&self, account_id: Uuid, token: u64, delay_ms: u64) {
        self.cancel_retry_timer(account_id);
        let delay_secs = (delay_ms as f64) / 1000.0;
        let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            ACTIVE_DELEGATE.with(|slot| {
                if let Some(delegate) = slot.borrow().as_ref() {
                    delegate.handle_retry_timer_fired(account_id, token);
                }
            });
        });
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(delay_secs, false, &block)
        };
        self.ivars().retry_timers.borrow_mut().insert(
            account_id,
            ScheduledRetryTimer {
                _token: token,
                timer,
            },
        );
    }

    fn cancel_retry_timer(&self, account_id: Uuid) {
        if let Some(entry) = self.ivars().retry_timers.borrow_mut().remove(&account_id) {
            entry.timer.invalidate();
        }
    }

    fn cancel_all_retry_timers(&self) {
        let timers: Vec<ScheduledRetryTimer> = self
            .ivars()
            .retry_timers
            .borrow_mut()
            .drain()
            .map(|(_, entry)| entry)
            .collect();
        for entry in timers {
            entry.timer.invalidate();
        }
    }

    fn handle_retry_timer_fired(&self, account_id: Uuid, token: u64) {
        if self.ivars().is_terminating.get() {
            return;
        }
        let _ = self.ivars().retry_timers.borrow_mut().remove(&account_id);
        let actions =
            self.ivars()
                .recovery
                .borrow_mut()
                .on_retry_timer_fired(account_id, token, unix_now());
        self.execute_recovery_actions(actions);
    }

    fn reload_webview_in_place(&self, account_id: Uuid) {
        let target = self
            .ivars()
            .webviews
            .borrow()
            .get(&account_id)
            .map(|entry| (entry.webview.clone(), entry.url.clone()));
        let Some((webview, original_url)) = target else {
            return;
        };

        self.ivars()
            .recovery
            .borrow_mut()
            .set_last_http_status(account_id, None);

        let current_url = unsafe {
            webview
                .URL()
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
        };

        let should_reload_current = current_url
            .as_deref()
            .is_some_and(|u| u.starts_with("https://"));

        if should_reload_current {
            let nav = unsafe { webview.reload() };
            if nav.is_some() {
                return;
            }
        }

        let ns_url_str = NSString::from_str(&original_url);
        if let Some(ns_url) = NSURL::URLWithString(&ns_url_str) {
            let request = NSURLRequest::requestWithURL(&ns_url);
            let _ = unsafe { webview.loadRequest(&request) };
        }
    }

    fn probe_session_health_on_wake(&self, account_id: Uuid) {
        let mtm = MainThreadMarker::from(self);
        let target = self
            .ivars()
            .webviews
            .borrow()
            .get(&account_id)
            .map(|entry| (entry.webview.clone(), entry.url.clone()));
        let Some((webview, original_url)) = target else {
            return;
        };

        let current_url = unsafe {
            webview
                .URL()
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
        };
        if !current_url
            .as_deref()
            .is_some_and(|u| u.starts_with("https://"))
        {
            let actions = self.ivars().recovery.borrow_mut().on_wake_probe_result(
                account_id,
                WakeProbeResult::Failed("Página não estava carregada ao acordar".to_string()),
                unix_now(),
            );
            self.execute_recovery_actions(actions);
            return;
        }

        let had_healthy_load = self.ivars().recovery.borrow().had_healthy_load(account_id);
        let world = unsafe { WKContentWorld::defaultClientWorld(mtm) };
        let ns_body = NSString::from_str(WAKE_HEALTH_PROBE_JS);

        let handler = RcBlock::new(move |result: *mut AnyObject, error: *mut NSError| {
            let probe_result = if !error.is_null() {
                let err_ref = unsafe { &*error };
                WakeProbeResult::Failed(format!(
                    "WebView indisponível ao acordar: {}",
                    err_ref.localizedDescription()
                ))
            } else {
                evaluate_wake_probe_js_result(result, &original_url, had_healthy_load)
            };

            ACTIVE_DELEGATE.with(|slot| {
                if let Some(delegate) = slot.borrow().as_ref() {
                    if delegate.ivars().is_terminating.get() {
                        return;
                    }
                    let actions = delegate.ivars().recovery.borrow_mut().on_wake_probe_result(
                        account_id,
                        probe_result,
                        unix_now(),
                    );
                    delegate.execute_recovery_actions(actions);
                }
            });
        });

        unsafe {
            webview.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                &ns_body,
                None,
                None,
                &world,
                Some(&handler),
            );
        }
    }

    fn handle_system_wake(&self) {
        if self.ivars().is_terminating.get() {
            return;
        }
        let actions = self
            .ivars()
            .recovery
            .borrow_mut()
            .on_system_wake(unix_now());
        self.execute_recovery_actions(actions);
        self.refresh_ui_after_recovery_change();
    }

    fn trigger_manual_retry(&self, account_id: Uuid) -> Result<(), String> {
        if !self.ivars().webviews.borrow().contains_key(&account_id) {
            return Err("conta não possui sessão ativa para reconectar".to_string());
        }
        let actions = self
            .ivars()
            .recovery
            .borrow_mut()
            .on_manual_retry(account_id, unix_now());
        self.execute_recovery_actions(actions);
        Ok(())
    }

    fn open_history_panel(&self) {
        if !self.activation_allows_games() {
            self.relayout_views();
            self.focus_active_surface();
            return;
        }
        self.ivars().overlay.set(MainOverlay::History);
        self.set_new_tab_error(None);
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.rebuild_history_panel();
        self.relayout_views();
        self.rebuild_status_menu();
        self.update_window_title();
        self.focus_active_surface();
    }

    fn close_history_panel(&self) {
        if self.ivars().overlay.get() != MainOverlay::History {
            return;
        }
        self.leave_info_panel();
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.relayout_views();
        self.rebuild_status_menu();
        self.update_window_title();
        self.focus_active_surface();
    }

    fn toggle_history_panel(&self) {
        if self.ivars().overlay.get() == MainOverlay::History {
            self.close_history_panel();
        } else {
            self.open_history_panel();
        }
    }

    fn rebuild_history_panel(&self) {
        let mtm = MainThreadMarker::from(self);
        let Some(controls) = self.ivars().history_controls.get() else {
            return;
        };

        let (groups, events) = {
            let guard = self.ivars().context.borrow();
            match guard.as_ref() {
                Some(ctx) => (
                    ctx.hub.sidebar_groups().unwrap_or_default(),
                    ctx.hub.list_session_events(None, 120).unwrap_or_default(),
                ),
                None => (Vec::new(), Vec::new()),
            }
        };

        let (active_count, reconnecting_count, attention_count, wake_count) = {
            let active = groups.iter().map(|g| g.active_count).sum::<usize>();
            let rec = self.ivars().recovery.borrow();
            (
                active,
                rec.reconnecting_count(),
                rec.attention_count(),
                rec.wake_reevaluations_count(),
            )
        };

        let summary = format!(
            "{active_count} ativa(s) · {reconnecting_count} reconectando · {attention_count} atenção necessária · {wake_count} retomada(s) após suspensão"
        );
        controls
            .summary_label
            .setStringValue(&NSString::from_str(&summary));

        let notif_text = if let Some(notifier) = self.ivars().notifier.borrow().as_ref() {
            let st = notifier.status();
            let mut line = format!(
                "Notificações macOS: {} · Permissão: {} · Enviadas: {}",
                st.backend.display_label(),
                st.permission_state.display_label(),
                st.dispatched_count
            );
            if let Some(reason) = st.fallback_reason {
                line.push_str(&format!("\n{reason}"));
            }
            line
        } else {
            "Notificações macOS: indisponíveis".to_string()
        };
        controls
            .notification_label
            .setStringValue(&NSString::from_str(&notif_text));

        let scroll_bounds = controls.scroll_view.bounds();
        let doc_w = scroll_bounds.size.width.max(520.0);
        let doc_view = FlippedView::new_with_frame(
            mtm,
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(doc_w, 200.0)),
        );

        let inner_w = (doc_w - theme::SPACE_6 * 2.0).clamp(360.0, 900.0);
        let pad_x = ((doc_w - inner_w) / 2.0).max(theme::SPACE_6).floor();
        let mut y = theme::SPACE_2;
        let mut action_account_ids: Vec<Uuid> = Vec::new();
        let section_gap = theme::SPACE_2;

        // Seção 1: Estado atual das sessões
        let status_heading = make_label(
            mtm,
            "Estado atual das sessões",
            NSRect::new(
                NSPoint::new(pad_x, y),
                NSSize::new(inner_w, Type::Section.line_height()),
            ),
            Type::Section,
            theme::TEXT_PRIMARY,
        );
        doc_view.addSubview(&status_heading);
        y += Type::Section.line_height() + section_gap;

        let all_accounts: Vec<(&str, &AccountProfile)> = groups
            .iter()
            .flat_map(|g| {
                g.accounts
                    .iter()
                    .map(move |acc| (g.group.name.as_str(), acc))
            })
            .collect();

        if all_accounts.is_empty() {
            let empty_lbl = make_label(
                mtm,
                "Nenhuma conta configurada ainda.",
                NSRect::new(
                    NSPoint::new(pad_x, y),
                    NSSize::new(inner_w, Type::Body.line_height()),
                ),
                Type::Body,
                theme::TEXT_SECONDARY,
            );
            doc_view.addSubview(&empty_lbl);
            y += Type::Body.line_height() + theme::SPACE_3;
        } else {
            let recovery = self.ivars().recovery.borrow();
            for (game_name, acc) in all_accounts {
                let tag = action_account_ids.len() as isize;
                action_account_ids.push(acc.id);

                let health = recovery.health_snapshot(acc.id);
                // Linha da sessão (`py-2 px-3`): título, detalhe no tom do estado e ações.
                let row_h = 2.0 * theme::SPACE_2 + 2.0 * theme::SPACE_4 + theme::SPACE_1;
                let tone = match &health.state {
                    SessionHealthState::AttentionRequired { .. } => Some(Tone::Danger),
                    SessionHealthState::Reconnecting { .. } => Some(Tone::Warning),
                    SessionHealthState::Active => None,
                    _ => None,
                };
                let detail_color = match &health.state {
                    SessionHealthState::Active => Tone::Success.text(),
                    _ => tone.map_or(theme::TEXT_SECONDARY, Tone::text),
                };

                let card = make_card(
                    mtm,
                    NSRect::new(NSPoint::new(pad_x, y), NSSize::new(inner_w, row_h)),
                    theme::RADIUS_LG,
                );
                if let Some(tone) = tone {
                    // Sessões pedindo atenção ganham o véu e o contorno do tom.
                    card.setFillColor(&tone.fill().color());
                    card.setBorderColor(&tone.border().with_alpha(0.45, 0.45).border());
                }

                let prefix = health_prefix(&health.state, acc.is_active);
                let heading_text = format!("{prefix} {game_name} · {}", acc.account_name);
                let title_w = (inner_w - 220.0).max(160.0);
                let title_lbl = make_label(
                    mtm,
                    &heading_text,
                    NSRect::new(
                        NSPoint::new(
                            theme::SPACE_3,
                            theme::SPACE_2 + theme::SPACE_4 + theme::SPACE_1,
                        ),
                        NSSize::new(title_w, theme::SPACE_4),
                    ),
                    Type::Label,
                    theme::TEXT_PRIMARY,
                );
                title_lbl.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                card.addSubview(&title_lbl);

                let detail_line = match &health.state {
                    SessionHealthState::Reconnecting {
                        delay_ms, reason, ..
                    } => format!(
                        "{} · próxima em {} · {}",
                        health.display_label,
                        format_backoff_duration(*delay_ms),
                        reason
                    ),
                    SessionHealthState::AttentionRequired { reason, .. } => {
                        format!("{} · {}", health.display_label, reason)
                    }
                    _ => {
                        let short_uuid = &acc.data_store_uuid.simple().to_string()[..8];
                        format!("{} · perfil {short_uuid}", health.display_label)
                    }
                };
                let detail_lbl = make_label(
                    mtm,
                    &detail_line,
                    NSRect::new(
                        NSPoint::new(theme::SPACE_3, theme::SPACE_2),
                        NSSize::new(title_w, theme::SPACE_4),
                    ),
                    Type::Caption,
                    detail_color,
                );
                detail_lbl.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                card.addSubview(&detail_lbl);

                let open_btn = self.make_button(
                    mtm,
                    if acc.is_active { "Abrir" } else { "Reabrir" },
                    NSRect::ZERO,
                    ButtonStyle::Bordered,
                    sel!(openAccountFromHistory:),
                    tag,
                );
                card.addSubview(&open_btn);
                let button_y = ((row_h - theme::CONTROL_HEIGHT) / 2.0).round();
                if acc.is_active {
                    let retry_btn = self.make_button(
                        mtm,
                        "Reconectar",
                        NSRect::ZERO,
                        ButtonStyle::Bordered,
                        sel!(retryAccountFromHistory:),
                        tag,
                    );
                    card.addSubview(&retry_btn);
                    place_buttons_right(
                        &[&open_btn, &retry_btn],
                        inner_w - theme::SPACE_3,
                        button_y,
                    );
                } else {
                    place_buttons_right(&[&open_btn], inner_w - theme::SPACE_3, button_y);
                }

                doc_view.addSubview(&card);
                y += row_h + theme::SPACE_2;
            }
        }

        y += theme::SPACE_4;

        // Seção 2: Histórico local de eventos em SQLite
        let events_heading = make_label(
            mtm,
            &format!("Histórico local ({} evento(s) recente(s))", events.len()),
            NSRect::new(
                NSPoint::new(pad_x, y),
                NSSize::new(inner_w, Type::Section.line_height()),
            ),
            Type::Section,
            theme::TEXT_PRIMARY,
        );
        doc_view.addSubview(&events_heading);
        y += Type::Section.line_height() + section_gap;

        if events.is_empty() {
            let empty_ev = make_label(
                mtm,
                "Nenhum evento de queda, reconexão, login ou retomada registrado ainda.",
                NSRect::new(
                    NSPoint::new(pad_x, y),
                    NSSize::new(inner_w, Type::Body.line_height()),
                ),
                Type::Body,
                theme::TEXT_SECONDARY,
            );
            doc_view.addSubview(&empty_ev);
            y += Type::Body.line_height() + theme::SPACE_3;
        } else {
            // Linha do evento: hora | etiqueta | conta e detalhe (`px-3`, `rounded-md`).
            let row_h = 2.0 * theme::SPACE_4 + 3.0 * theme::SPACE_1;
            let time_w = 16.0 * theme::SPACE_1;
            let badge_x = theme::SPACE_3 + time_w + theme::SPACE_2;
            let badge_w = 21.0 * theme::SPACE_1;
            let text_x = badge_x + badge_w + theme::SPACE_2;
            let text_w = (inner_w - text_x - theme::SPACE_3).max(160.0);
            let mid_y = (row_h - theme::SPACE_4) / 2.0;
            let text_y = (row_h - 2.0 * theme::SPACE_4) / 2.0;
            for ev in &events {
                let row = make_card(
                    mtm,
                    NSRect::new(NSPoint::new(pad_x, y), NSSize::new(inner_w, row_h)),
                    theme::RADIUS_MD,
                );

                let ts = format_unix_time_utc_short(ev.created_at);
                let ts_lbl = make_label(
                    mtm,
                    &ts,
                    NSRect::new(
                        NSPoint::new(theme::SPACE_3, mid_y),
                        NSSize::new(time_w, theme::SPACE_4),
                    ),
                    Type::Tabular,
                    theme::TEXT_SECONDARY,
                );
                row.addSubview(&ts_lbl);

                let badge_color = match ev.event_kind {
                    SessionEventKind::Disconnected
                    | SessionEventKind::ReconnectExhausted
                    | SessionEventKind::ProlongedDisconnect => Tone::Danger.text(),
                    SessionEventKind::LoginRequired
                    | SessionEventKind::ReconnectAttempt
                    | SessionEventKind::FreezeDetected => Tone::Warning.text(),
                    SessionEventKind::Recovered => Tone::Success.text(),
                    SessionEventKind::ReconnectCancelled => theme::TEXT_SECONDARY,
                    SessionEventKind::WakeReevaluation => theme::ACCENT_TEXT,
                };
                let badge_lbl = make_label(
                    mtm,
                    ev.event_kind.display_badge(),
                    NSRect::new(
                        NSPoint::new(badge_x, mid_y),
                        NSSize::new(badge_w, theme::SPACE_4),
                    ),
                    Type::CaptionStrong,
                    badge_color,
                );
                row.addSubview(&badge_lbl);

                let account_line = format!("{} · {}", ev.game_name, ev.account_name);
                let acc_lbl = make_label(
                    mtm,
                    &account_line,
                    NSRect::new(
                        NSPoint::new(text_x, text_y + theme::SPACE_4),
                        NSSize::new(text_w, theme::SPACE_4),
                    ),
                    Type::Label,
                    theme::TEXT_PRIMARY,
                );
                acc_lbl.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                row.addSubview(&acc_lbl);

                let det_lbl = make_label(
                    mtm,
                    &ev.detail,
                    NSRect::new(
                        NSPoint::new(text_x, text_y),
                        NSSize::new(text_w, theme::SPACE_4),
                    ),
                    Type::Caption,
                    theme::TEXT_SECONDARY,
                );
                det_lbl.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                row.addSubview(&det_lbl);

                doc_view.addSubview(&row);
                y += row_h + theme::SPACE_1;
            }
        }

        let final_h = (y + theme::SPACE_3).max(scroll_bounds.size.height);
        doc_view.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(doc_w, final_h),
        ));
        controls.scroll_view.setDocumentView(Some(&doc_view));
        *self.ivars().history_action_account_ids.borrow_mut() = action_account_ids;
    }

    /// Fecha um painel de consulta (Histórico ou Catálogo) e volta ao jogo,
    /// ou à nova aba quando não há sessão aberta.
    fn leave_info_panel(&self) {
        let has_selected = self.current_selected_account_id().is_some()
            && !self.ivars().webviews.borrow().is_empty();
        self.ivars().overlay.set(if has_selected {
            MainOverlay::None
        } else {
            MainOverlay::NewTab
        });
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.relayout_views();
        self.rebuild_status_menu();
        self.update_window_title();
        self.focus_active_surface();
    }

    /// Reconstrói o painel de consulta visível, se houver (sessões mudaram).
    fn rebuild_info_panel(&self) {
        match self.ivars().overlay.get() {
            MainOverlay::History => self.rebuild_history_panel(),
            MainOverlay::Catalog => self.rebuild_catalog_panel(),
            MainOverlay::Settings => self.rebuild_settings_panel(),
            MainOverlay::PokeAfk => {
                self.sync_pokeafk_theme();
                self.push_pokeafk_ui_state();
            }
            MainOverlay::None | MainOverlay::NewTab | MainOverlay::Login => {
                if self.ivars().side_panel_mode.get() == SidePanelMode::PokeAfk {
                    self.push_pokeafk_ui_state();
                }
            }
        }
    }

    fn build_login_panel(&self, mtm: MainThreadMarker, bounds: NSRect) -> LoginControls {
        let overlay = NSView::initWithFrame(NSView::alloc(mtm), bounds);
        overlay.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );

        let card = make_card(
            mtm,
            centered_card_rect(bounds, LOGIN_CARD_WIDTH, LOGIN_CARD_HEIGHT),
            theme::RADIUS_XL,
        );
        let pad = theme::SPACE_6;
        let content_w = LOGIN_CARD_WIDTH - 2.0 * pad;
        let mut column = Column::new(pad, content_w, LOGIN_CARD_HEIGHT - pad);

        let heading = make_label(
            mtm,
            "Cofre de login da conta",
            column.take(Type::Title.line_height(), theme::SPACE_1),
            Type::Title,
            theme::TEXT_PRIMARY,
        );
        card.addSubview(&heading);

        let subtitle_label = make_label(
            mtm,
            "",
            column.take(Type::Label.line_height(), theme::SPACE_2),
            Type::Label,
            theme::TEXT_SECONDARY,
        );
        subtitle_label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        card.addSubview(&subtitle_label);

        let explainer = make_wrapping_label(
            mtm,
            "Fica só nas Chaves deste Mac, sem iCloud. O Idle Hub não preenche o jogo: digite os dados no formulário do próprio jogo. Revelar ou copiar a senha pede autenticação.",
            column.take(3.0 * Type::Body.line_height(), theme::SPACE_4),
            Type::Body,
            theme::TEXT_SECONDARY,
        );
        card.addSubview(&explainer);

        let field_label = |text: &str, column: &mut Column| {
            let label = make_label(
                mtm,
                text,
                column.take(Type::Label.line_height(), theme::SPACE_1),
                Type::Label,
                theme::TEXT_PRIMARY,
            );
            card.addSubview(&label);
        };

        field_label("Usuário ou login", &mut column);
        let username_field = make_input_field(
            mtm,
            "Ex.: e-mail ou nome de usuário no jogo",
            column.take(theme::CONTROL_HEIGHT, theme::SPACE_3),
        );
        username_field.setAccessibilityLabel(Some(ns_string!("Usuário ou login")));
        card.addSubview(&username_field);

        field_label("Senha", &mut column);
        let password_field = NSSecureTextField::initWithFrame(
            NSSecureTextField::alloc(mtm),
            column.take(theme::CONTROL_HEIGHT, theme::SPACE_2),
        );
        theme::style_text_field(&password_field);
        password_field.setAccessibilityLabel(Some(ns_string!("Senha")));
        card.addSubview(&password_field);

        let row = column.take(theme::CONTROL_HEIGHT, theme::SPACE_3);
        let reveal_button = self.make_button(
            mtm,
            "Revelar senha",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(toggleRevealGameLogin:),
            -1,
        );
        // A largura cabe o título alternativo ("Ocultar senha" tem o mesmo tamanho).
        let reveal_w = reveal_button.fitting_width();
        reveal_button.setFrame(NSRect::new(
            row.origin,
            NSSize::new(reveal_w, theme::CONTROL_HEIGHT),
        ));
        card.addSubview(&reveal_button);
        let copy_button = self.make_button(
            mtm,
            "Copiar senha",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(copyGameLoginPassword:),
            -1,
        );
        let copy_x = row.origin.x + reveal_w + theme::SPACE_2;
        let copy_w = copy_button.fitting_width();
        copy_button.setFrame(NSRect::new(
            NSPoint::new(copy_x, row.origin.y),
            NSSize::new(copy_w, theme::CONTROL_HEIGHT),
        ));
        card.addSubview(&copy_button);
        let revealed_x = copy_x + copy_w + theme::SPACE_3;
        let revealed_label = make_label(
            mtm,
            "",
            NSRect::new(
                NSPoint::new(
                    revealed_x,
                    row.origin.y + (theme::CONTROL_HEIGHT - Type::Mono.line_height()) / 2.0,
                ),
                NSSize::new(pad + content_w - revealed_x, Type::Mono.line_height()),
            ),
            Type::Mono,
            theme::TEXT_PRIMARY,
        );
        revealed_label.setSelectable(true);
        revealed_label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        revealed_label.setAccessibilityLabel(Some(ns_string!("Senha revelada")));
        revealed_label.setHidden(true);
        card.addSubview(&revealed_label);

        field_label("Nota (opcional)", &mut column);
        let note_field = make_input_field(
            mtm,
            "Ex.: servidor, personagem ou dica de recuperação",
            column.take(theme::CONTROL_HEIGHT, theme::SPACE_4),
        );
        note_field.setAccessibilityLabel(Some(ns_string!("Nota (opcional)")));
        card.addSubview(&note_field);

        let (feedback_box, feedback_label) =
            make_notice(mtm, column.take(NOTICE_HEIGHT, theme::SPACE_4), Tone::Info);
        feedback_box.setHidden(true);
        card.addSubview(&feedback_box);
        debug_assert!(column.top >= pad + theme::CONTROL_HEIGHT);

        let delete_button = self.make_button(
            mtm,
            "Excluir login",
            NSRect::ZERO,
            ButtonStyle::Destructive,
            sel!(deleteGameLogin:),
            -1,
        );
        delete_button.setFrame(NSRect::new(
            NSPoint::new(pad, pad),
            NSSize::new(delete_button.fitting_width(), theme::CONTROL_HEIGHT),
        ));
        card.addSubview(&delete_button);

        let close_button = self.make_button(
            mtm,
            "Fechar",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(closeLoginPanel:),
            -1,
        );
        close_button.setKeyEquivalent(ns_string!("\u{1b}"));
        close_button.setAccessibilityHelp(Some(ns_string!("Esc")));
        card.addSubview(&close_button);

        let save_button = self.make_button(
            mtm,
            "Salvar",
            NSRect::ZERO,
            ButtonStyle::Primary,
            sel!(saveGameLogin:),
            -1,
        );
        save_button.setKeyEquivalent(ns_string!("\r"));
        save_button.setAccessibilityHelp(Some(ns_string!("Return")));
        card.addSubview(&save_button);
        place_buttons_right(&[&save_button, &close_button], LOGIN_CARD_WIDTH - pad, pad);

        unsafe {
            username_field.setNextKeyView(Some(&password_field));
            password_field.setNextKeyView(Some(&reveal_button));
            reveal_button.setNextKeyView(Some(&copy_button));
            copy_button.setNextKeyView(Some(&note_field));
            note_field.setNextKeyView(Some(&delete_button));
            delete_button.setNextKeyView(Some(&close_button));
            close_button.setNextKeyView(Some(&save_button));
            save_button.setNextKeyView(Some(&username_field));
        }

        overlay.addSubview(&card);

        LoginControls {
            overlay,
            card,
            subtitle_label,
            username_field,
            password_field,
            revealed_label,
            note_field,
            feedback_box,
            feedback_label,
            reveal_button: Retained::into_super(reveal_button),
            copy_button: Retained::into_super(copy_button),
            delete_button: Retained::into_super(delete_button),
            close_button: Retained::into_super(close_button),
            save_button: Retained::into_super(save_button),
        }
    }

    fn account_has_login(&self, account_id: Uuid) -> bool {
        let guard = self.ivars().context.borrow();
        guard
            .as_ref()
            .is_some_and(|ctx| ctx.login_vault.has_login(account_id))
    }

    /// Abre o cofre da conta: usuário e nota vêm do Keychain sem ler a senha.
    fn open_login_panel(&self, account_id: Uuid) -> Result<(), String> {
        let (account, game_name, details) = {
            let guard = self.ivars().context.borrow();
            let ctx = guard.as_ref().expect("RuntimeContext indisponível");
            let Some(account) = ctx.hub.find_account(account_id).ok().flatten() else {
                return Err(format!("Conta não encontrada ({account_id})."));
            };
            let game_name = ctx
                .hub
                .group_name_for_account(account_id)
                .unwrap_or_else(|_| "Jogo".to_string());
            (account, game_name, ctx.login_vault.details(account_id))
        };
        let Some(controls) = self.ivars().login_controls.get() else {
            return Err("Painel do cofre indisponível.".to_string());
        };

        self.reset_login_panel();
        controls
            .subtitle_label
            .setStringValue(&NSString::from_str(&format!(
                "{game_name} · {}",
                account.account_name
            )));
        let feedback = match details {
            Ok(Some(details)) => {
                controls
                    .username_field
                    .setStringValue(&NSString::from_str(&details.username));
                controls.note_field.setStringValue(&NSString::from_str(
                    details.note.as_deref().unwrap_or_default(),
                ));
                None
            }
            Ok(None) => None,
            Err(err) => Some(LoginFeedback::error(format!(
                "Não foi possível ler o login nas Chaves do macOS: {err}"
            ))),
        };
        self.ivars().login_account_id.set(Some(account_id));
        self.set_login_feedback(feedback);
        self.sync_login_panel_controls();

        *self.ivars().sidebar_notice.borrow_mut() = None;
        self.ivars().overlay.set(MainOverlay::Login);
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.relayout_views();
        self.rebuild_status_menu();
        self.update_window_title();
        self.focus_active_surface();
        Ok(())
    }

    fn close_login_panel(&self) {
        if self.ivars().overlay.get() == MainOverlay::Login {
            self.reset_login_panel();
            self.leave_info_panel();
        }
    }

    /// Esquece a conta do painel e apaga do formulário tudo o que foi digitado ou revelado.
    fn reset_login_panel(&self) {
        self.cancel_pending_login_auth();
        self.hide_revealed_password();
        self.ivars().login_account_id.set(None);
        self.set_login_feedback(None);
        if let Some(controls) = self.ivars().login_controls.get() {
            controls.username_field.setStringValue(ns_string!(""));
            controls.password_field.setStringValue(ns_string!(""));
            controls.note_field.setStringValue(ns_string!(""));
        }
    }

    fn hide_revealed_password(&self) {
        self.ivars().login_password_revealed.set(false);
        if let Some(controls) = self.ivars().login_controls.get() {
            controls.revealed_label.setStringValue(ns_string!(""));
            controls.revealed_label.setHidden(true);
            controls.reveal_button.setTitle(ns_string!("Revelar senha"));
        }
    }

    fn cancel_pending_login_auth(&self) {
        if let Some(pending) = self.ivars().pending_login_auth.borrow_mut().take() {
            unsafe { pending.context.invalidate() };
        }
    }

    fn set_login_feedback(&self, feedback: Option<LoginFeedback>) {
        if let Some(controls) = self.ivars().login_controls.get() {
            match &feedback {
                Some(item) => {
                    let tone = if item.is_error {
                        Tone::Danger
                    } else {
                        Tone::Info
                    };
                    theme::style_notice(&controls.feedback_box, &controls.feedback_label, tone);
                    controls
                        .feedback_label
                        .setStringValue(&NSString::from_str(&item.message));
                    controls.feedback_box.setHidden(false);
                }
                None => {
                    controls.feedback_label.setStringValue(ns_string!(""));
                    controls.feedback_box.setHidden(true);
                }
            }
        }
        *self.ivars().login_feedback.borrow_mut() = feedback;
    }

    fn sync_login_panel_controls(&self) {
        let Some(controls) = self.ivars().login_controls.get() else {
            return;
        };
        let has_login = self
            .ivars()
            .login_account_id
            .get()
            .is_some_and(|id| self.account_has_login(id));
        controls
            .password_field
            .setPlaceholderString(Some(if has_login {
                ns_string!("Deixe em branco para manter a senha salva")
            } else {
                ns_string!("Senha da conta no jogo")
            }));
        controls.reveal_button.setEnabled(has_login);
        controls.copy_button.setEnabled(has_login);
        controls.delete_button.setEnabled(has_login);
        controls
            .reveal_button
            .setTitle(if self.ivars().login_password_revealed.get() {
                ns_string!("Ocultar senha")
            } else {
                ns_string!("Revelar senha")
            });
    }

    /// Envia o formulário do cofre. Senha vazia mantém a senha já salva.
    fn save_login_from_panel(&self) -> Result<(), String> {
        let Some(account_id) = self.ivars().login_account_id.get() else {
            return Err("Abra o cofre de uma conta antes de salvar.".to_string());
        };
        let Some(controls) = self.ivars().login_controls.get() else {
            return Err("Painel do cofre indisponível.".to_string());
        };
        let draft = GameLoginDraft {
            username: controls.username_field.stringValue().to_string(),
            password: controls.password_field.stringValue().to_string(),
            note: controls.note_field.stringValue().to_string(),
        };
        let result = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard.as_mut().expect("RuntimeContext indisponível");
            ctx.login_vault.save(account_id, &draft)
        };
        drop(draft);

        match result {
            Ok(details) => {
                controls.password_field.setStringValue(ns_string!(""));
                controls
                    .username_field
                    .setStringValue(&NSString::from_str(&details.username));
                controls.note_field.setStringValue(&NSString::from_str(
                    details.note.as_deref().unwrap_or_default(),
                ));
                self.hide_revealed_password();
                self.set_login_feedback(Some(LoginFeedback::info(
                    "Login salvo nas Chaves deste Mac.",
                )));
                self.sync_login_panel_controls();
                self.rebuild_sidebar();
                Ok(())
            }
            Err(err) => {
                let message = err.to_string();
                self.set_login_feedback(Some(LoginFeedback::error(message.clone())));
                Err(message)
            }
        }
    }

    fn delete_login_from_panel(&self) -> Result<(), String> {
        let Some(account_id) = self.ivars().login_account_id.get() else {
            return Err("Abra o cofre de uma conta antes de excluir.".to_string());
        };
        let result = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard.as_mut().expect("RuntimeContext indisponível");
            ctx.login_vault.delete(account_id)
        };
        match result {
            Ok(()) => {
                self.reset_login_panel();
                self.ivars().login_account_id.set(Some(account_id));
                self.set_login_feedback(Some(LoginFeedback::info(
                    "Login excluído das Chaves deste Mac.",
                )));
                self.sync_login_panel_controls();
                self.rebuild_sidebar();
                Ok(())
            }
            Err(err) => {
                let message = format!("Não foi possível excluir o login: {err}");
                self.set_login_feedback(Some(LoginFeedback::error(message.clone())));
                Err(message)
            }
        }
    }

    /// Confirmação nativa (`NSAlert`) para ações destrutivas iniciadas pela interface.
    fn confirm_destructive(&self, message: &str, informative: &str, confirm_title: &str) -> bool {
        let mtm = MainThreadMarker::from(self);
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Warning);
        alert.setMessageText(&NSString::from_str(message));
        alert.setInformativeText(&NSString::from_str(informative));
        alert.addButtonWithTitle(&NSString::from_str(confirm_title));
        alert.addButtonWithTitle(ns_string!("Cancelar"));
        alert.runModal() == NSAlertFirstButtonReturn
    }

    /// Pede autenticação local (LocalAuthentication) antes de revelar ou copiar a senha.
    /// O resultado chega em `LinkUiEvent::LoginAuthCompleted`.
    fn request_login_secret(&self, action: LoginSecretAction) -> Result<(), String> {
        let Some(account_id) = self.ivars().login_account_id.get() else {
            return Err("Abra o cofre de uma conta antes de revelar a senha.".to_string());
        };
        if !self.account_has_login(account_id) {
            return Err(LoginVaultError::NotFound.to_string());
        }
        if self.ivars().pending_login_auth.borrow().is_some() {
            return Err("Já há uma autenticação local em andamento.".to_string());
        }
        let (account_name, tx) = {
            let guard = self.ivars().context.borrow();
            let ctx = guard.as_ref().expect("RuntimeContext indisponível");
            let name = ctx
                .hub
                .find_account(account_id)
                .ok()
                .flatten()
                .map(|account| account.account_name)
                .unwrap_or_else(|| "conta".to_string());
            (name, ctx.link_event_tx.clone())
        };

        let context = unsafe { LAContext::init(LAContext::alloc()) };
        if let Err(err) =
            unsafe { context.canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthentication) }
        {
            let message = format!(
                "Autenticação local indisponível neste Mac: {}",
                err.localizedDescription()
            );
            self.set_login_feedback(Some(LoginFeedback::error(message.clone())));
            return Err(message);
        }

        let request_id = self.ivars().next_login_auth_id.get();
        self.ivars().next_login_auth_id.set(request_id + 1);
        let reason = NSString::from_str(&action.auth_reason(&account_name));
        let reply = RcBlock::new(move |success: Bool, error: *mut NSError| {
            let result = if success.as_bool() {
                Ok(())
            } else {
                Err(LoginAuthFailure::from_ns_error(unsafe { error.as_ref() }))
            };
            let _ = tx.send(LinkUiEvent::LoginAuthCompleted { request_id, result });
            wake_main_thread();
        });
        unsafe {
            context.evaluatePolicy_localizedReason_reply(
                LAPolicy::DeviceOwnerAuthentication,
                &reason,
                &reply,
            );
        }
        *self.ivars().pending_login_auth.borrow_mut() = Some(PendingLoginAuth {
            request_id,
            account_id,
            action,
            context,
        });
        self.set_login_feedback(Some(LoginFeedback::info(format!(
            "Confirme sua identidade para {} a senha.",
            action.verb()
        ))));
        Ok(())
    }

    fn handle_login_auth_completed(&self, request_id: u64, result: Result<(), LoginAuthFailure>) {
        let pending = {
            let mut slot = self.ivars().pending_login_auth.borrow_mut();
            match slot.as_ref() {
                Some(pending) if pending.request_id == request_id => slot.take(),
                _ => None,
            }
        };
        // Pedido cancelado ou substituído (painel fechado, outra conta aberta).
        let Some(pending) = pending else {
            return;
        };
        if self.ivars().overlay.get() != MainOverlay::Login
            || self.ivars().login_account_id.get() != Some(pending.account_id)
        {
            return;
        }
        if let Err(failure) = result {
            let feedback = if failure.cancelled {
                LoginFeedback::info("Autenticação cancelada. A senha continua protegida.")
            } else {
                LoginFeedback::error(format!("Autenticação local falhou: {}", failure.message))
            };
            self.set_login_feedback(Some(feedback));
            return;
        }

        let grant = LocalAuthGrant::after_successful_local_authentication();
        let password = {
            let guard = self.ivars().context.borrow();
            let ctx = guard.as_ref().expect("RuntimeContext indisponível");
            ctx.login_vault.reveal_password(pending.account_id, grant)
        };
        let password = match password {
            Ok(password) => password,
            Err(err) => {
                self.set_login_feedback(Some(LoginFeedback::error(format!(
                    "Não foi possível ler a senha: {err}"
                ))));
                return;
            }
        };

        match pending.action {
            LoginSecretAction::Reveal => {
                if let Some(controls) = self.ivars().login_controls.get() {
                    controls
                        .revealed_label
                        .setStringValue(&NSString::from_str(password.expose()));
                    controls.revealed_label.setHidden(false);
                }
                self.ivars().login_password_revealed.set(true);
                self.set_login_feedback(Some(LoginFeedback::info(
                    "Senha visível. Digite-a no formulário do jogo e oculte ao terminar.",
                )));
                self.sync_login_panel_controls();
            }
            LoginSecretAction::Copy => {
                let change_count = copy_secret_to_pasteboard(password.expose());
                let tx = {
                    let guard = self.ivars().context.borrow();
                    guard.as_ref().map(|ctx| ctx.link_event_tx.clone())
                };
                if let Some(tx) = tx {
                    thread::spawn(move || {
                        thread::sleep(Duration::from_secs(COPIED_PASSWORD_CLEAR_SECS));
                        let _ = tx.send(LinkUiEvent::ClearCopiedPassword { change_count });
                        wake_main_thread();
                    });
                }
                self.set_login_feedback(Some(LoginFeedback::info(format!(
                    "Senha copiada. A área de transferência será limpa em {COPIED_PASSWORD_CLEAR_SECS} s se não for alterada."
                ))));
            }
        }
    }

    fn login_vault_status_json(&self, groups: &[GameGroupView]) -> Value {
        let accounts_with_login: Vec<String> = groups
            .iter()
            .flat_map(|g| g.accounts.iter())
            .filter(|account| self.account_has_login(account.id))
            .map(|account| account.id.to_string())
            .collect();
        let feedback = self.ivars().login_feedback.borrow();
        let pending_action = self
            .ivars()
            .pending_login_auth
            .borrow()
            .as_ref()
            .map(|pending| pending.action.as_str());
        let service = self
            .ivars()
            .context
            .borrow()
            .as_ref()
            .map(|ctx| ctx.config.login_vault_service.clone());
        json!({
            "keychain_service": service,
            "showing_panel": self.ivars().overlay.get() == MainOverlay::Login,
            "panel_account_id": self.ivars().login_account_id.get().map(|id| id.to_string()),
            "password_revealed": self.ivars().login_password_revealed.get(),
            "pending_auth_action": pending_action,
            "feedback": feedback.as_ref().map(|f| f.message.clone()),
            "feedback_is_error": feedback.as_ref().map(|f| f.is_error),
            "accounts_with_login": accounts_with_login,
        })
    }

    fn build_catalog_panel(&self, mtm: MainThreadMarker, bounds: NSRect) -> CatalogControls {
        let overlay = NSView::initWithFrame(NSView::alloc(mtm), bounds);
        overlay.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        overlay.setWantsLayer(true);

        let refresh_button = self.make_button(
            mtm,
            "Atualizando…",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(refreshCatalog:),
            -1,
        );
        refresh_button.setToolTip(Some(ns_string!(
            "Consultar o serviço do Idle Hub por uma versão mais nova do catálogo"
        )));
        let close_button = self.make_button(
            mtm,
            "Voltar ao jogo",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(closeCatalogPanel:),
            -1,
        );
        close_button.setKeyEquivalent(ns_string!("\u{1b}"));
        // Largura do cabeçalho medida com o título mais longo ("Atualizando…").
        let (header_bar, summary_label) = self.build_screen_header(
            mtm,
            bounds.size.width.max(480.0),
            "Catálogo de jogos",
            &[&refresh_button, &close_button],
        );
        refresh_button.setTitle(ns_string!("Atualizar"));
        overlay.addSubview(&header_bar);

        let scroll_view = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), bounds);
        scroll_view.setBorderType(NSBorderType::NoBorder);
        scroll_view.setHasVerticalScroller(true);
        scroll_view.setDrawsBackground(false);
        overlay.addSubview(&scroll_view);

        unsafe {
            refresh_button.setNextKeyView(Some(&close_button));
            close_button.setNextKeyView(Some(&refresh_button));
        }

        let controls = CatalogControls {
            overlay,
            header_bar: Retained::into_super(header_bar),
            summary_label,
            refresh_button: Retained::into_super(refresh_button),
            close_button: Retained::into_super(close_button),
            scroll_view,
        };
        layout_catalog_panel(&controls, bounds);
        controls
    }

    fn open_catalog_panel(&self) {
        if !self.activation_allows_games() {
            self.relayout_views();
            self.focus_active_surface();
            return;
        }
        self.ivars().overlay.set(MainOverlay::Catalog);
        self.set_new_tab_error(None);
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.rebuild_catalog_panel();
        self.relayout_views();
        self.rebuild_status_menu();
        self.update_window_title();
        self.focus_active_surface();
        self.spawn_catalog_refresh();
    }

    fn close_catalog_panel(&self) {
        if self.ivars().overlay.get() != MainOverlay::Catalog {
            return;
        }
        self.leave_info_panel();
    }

    /// Consulta o serviço em segundo plano com o `ETag` da cópia local; o
    /// resultado volta ao thread principal por [`LinkUiEvent::CatalogFetched`].
    fn spawn_catalog_refresh(&self) {
        if self.ivars().catalog_state.borrow().refreshing {
            return;
        }
        let (link_event_tx, etag) = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            // Cópia local ilegível: pede o catálogo completo para substituí-la.
            let etag = ctx.hub.catalog_if_none_match().ok().flatten();
            (ctx.link_event_tx.clone(), etag)
        };
        let (hub_client, hub_url) = {
            let act = self.ivars().activation.borrow();
            (act.hub_client(), act.service_hub_url().to_string())
        };

        let spawned = thread::Builder::new()
            .name("idle-hub-catalog".into())
            .spawn(move || {
                let result = hub_client.fetch_catalog(&hub_url, etag.as_deref());
                let _ = link_event_tx.send(LinkUiEvent::CatalogFetched { result });
                wake_main_thread();
            });
        if spawned.is_ok() {
            self.ivars().catalog_state.borrow_mut().refreshing = true;
            if self.ivars().overlay.get() == MainOverlay::Catalog {
                self.rebuild_catalog_panel();
            }
        }
    }

    fn apply_catalog_fetch(&self, result: Result<CatalogFetch, HubApiError>) {
        let refresh = {
            let mut guard = self.ivars().context.borrow_mut();
            let Some(ctx) = guard.as_mut() else {
                return;
            };
            ctx.hub.apply_catalog_fetch(result, unix_now())
        };
        let freshness = match refresh {
            Ok(refresh) => refresh.freshness,
            Err(err) => CatalogFreshness::Unavailable {
                reason: err.to_string(),
            },
        };
        if let CatalogFreshness::Unavailable { reason } = &freshness {
            eprintln!("[idle-hub] catálogo: usando a cópia local ({reason})");
        }
        {
            let mut state = self.ivars().catalog_state.borrow_mut();
            state.refreshing = false;
            state.freshness = Some(freshness);
        }
        if self.ivars().overlay.get() == MainOverlay::Catalog {
            self.rebuild_catalog_panel();
        }
    }

    /// **Adicionar conta**: abre o formulário normal de nova aba com a URL
    /// oficial e o nome do jogo. O envio passa por `HubManager::open_new_tab`,
    /// que aplica o limite de sessões simultâneas por jogo.
    fn add_account_from_catalog(&self, index: usize) -> Option<NewTabPrefill> {
        let prefill = self
            .ivars()
            .catalog_cards
            .borrow()
            .get(index)
            .map(|card| card.add_account.clone())?;
        self.open_new_tab_panel_with(Some(prefill.clone()));
        Some(prefill)
    }

    /// ⌘+clique nos botões do TopIdle e das lives abre no navegador padrão; o
    /// clique simples, no painel lateral.
    fn panel_target_for_click(&self) -> PanelTarget {
        let mtm = MainThreadMarker::from(self);
        let command_held = NSApplication::sharedApplication(mtm)
            .currentEvent()
            .is_some_and(|event| {
                event
                    .modifierFlags()
                    .contains(NSEventModifierFlags::Command)
            });
        if command_held {
            PanelTarget::Browser
        } else {
            PanelTarget::Panel
        }
    }

    /// **Votar no TopIdle**: abre o link oficial do jogo da ficha `index` no
    /// painel (ou no navegador padrão); o usuário confirma o voto no próprio TopIdle.
    fn vote_on_topidle_from_catalog(
        &self,
        index: usize,
        target: PanelTarget,
    ) -> Result<OpenedTopIdleLink, String> {
        let (vote_url, game_name) = self
            .ivars()
            .catalog_cards
            .borrow()
            .get(index)
            .and_then(|card| {
                Some((
                    card.topidle_vote_url.clone()?,
                    card.add_account.game_name.clone(),
                ))
            })
            .ok_or_else(|| "a ficha não tem vínculo com o TopIdle".to_string())?;
        self.open_topidle_link(&vote_url, Some(&format!("Votação de {game_name}")), target)
    }

    fn open_topidle_ranking(&self, target: PanelTarget) -> Result<OpenedTopIdleLink, String> {
        self.open_topidle_link(TOPIDLE_RANKING_URL, Some("Ranking mensal"), target)
    }

    /// Único caminho de links do TopIdle até o painel ou o navegador padrão:
    /// revalida o link (HTTPS, host oficial, sem dados de conta) antes de carregar
    /// a página no painel ou de entregá-lo ao `NSWorkspace`.
    fn open_topidle_link(
        &self,
        raw: &str,
        title: Option<&str>,
        target: PanelTarget,
    ) -> Result<OpenedTopIdleLink, String> {
        self.open_topidle_link_for_account(raw, title, target, None)
    }

    fn open_topidle_link_for_account(
        &self,
        raw: &str,
        title: Option<&str>,
        target: PanelTarget,
        account_id: Option<Uuid>,
    ) -> Result<OpenedTopIdleLink, String> {
        let url = validate_topidle_link(raw).map_err(|err| err.to_string())?;
        let default_browser_app_path = match target {
            PanelTarget::Browser => {
                let (app_path, opened) = self.open_url_in_default_browser(&url);
                if !opened {
                    return Err(format!("o navegador padrão não abriu {url}"));
                }
                app_path
            }
            PanelTarget::Panel => {
                self.show_topidle_in_panel(&url, title.unwrap_or("TopIdle"), account_id)?;
                None
            }
        };
        Ok(OpenedTopIdleLink {
            url,
            target,
            default_browser_app_path,
        })
    }

    /// Abre o painel lateral (se fechado ou em outro modo) com a página do TopIdle ao lado do jogo.
    /// As sessões de jogo não são recarregadas: só a área dos jogos é redimensionada.
    fn show_topidle_in_panel(
        &self,
        url: &str,
        title: &str,
        account_id: Option<Uuid>,
    ) -> Result<(), String> {
        if self.ivars().window_state.get() != WindowState::Visible {
            self.apply_window_state(WindowState::Visible);
        }
        if !self.ivars().showing_live_panel.get()
            || self.ivars().side_panel_mode.get() != SidePanelMode::Live
        {
            self.open_live_panel();
        }
        self.start_panel_webview(PanelPage::TopIdle {
            url: url.to_string(),
            title: title.to_string(),
            account_id,
        });
        let webview = self
            .ivars()
            .panel_session
            .borrow()
            .as_ref()
            .map(|session| session.webview.clone())
            .ok_or_else(|| "painel lateral indisponível".to_string())?;
        if let Some(window) = self.ivars().window.get() {
            let _ = window.makeFirstResponder(Some(&webview));
        }
        Ok(())
    }

    fn rebuild_catalog_panel(&self) {
        let mtm = MainThreadMarker::from(self);
        let Some(controls) = self.ivars().catalog_controls.get() else {
            return;
        };

        let (snapshot, active_counts) = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            let snapshot = ctx.hub.catalog_snapshot();
            let active_counts: Vec<usize> = match &snapshot {
                Ok(Some(snap)) => snap
                    .catalog
                    .games
                    .iter()
                    .map(|game| ctx.hub.active_sessions_for_url(&game.url).unwrap_or(0))
                    .collect(),
                _ => Vec::new(),
            };
            (snapshot, active_counts)
        };
        let (refreshing, freshness) = {
            let state = self.ivars().catalog_state.borrow();
            (state.refreshing, state.freshness.clone())
        };
        let now = unix_now();

        let (snapshot, read_error) = match snapshot {
            Ok(snapshot) => (snapshot, None),
            Err(err) => (None, Some(err.to_string())),
        };

        let summary = match &snapshot {
            Some(snap) => format!(
                "Versão {} · {} jogo(s) · recebida {}",
                snap.catalog.version,
                snap.catalog.games.len(),
                format_elapsed_since(snap.fetched_at, now)
            ),
            None if refreshing => "Consultando o serviço do Idle Hub…".to_string(),
            None => "Nenhuma versão do catálogo salva neste Mac".to_string(),
        };
        controls
            .summary_label
            .setStringValue(&NSString::from_str(&summary));
        controls.refresh_button.setEnabled(!refreshing);
        controls
            .refresh_button
            .setTitle(&NSString::from_str(if refreshing {
                "Atualizando…"
            } else {
                "Atualizar"
            }));

        // Indicação discreta: só aparece quando a lista pode estar desatualizada.
        let notice = match (&read_error, &freshness, &snapshot) {
            (Some(err), _, _) => Some(format!(
                "Não foi possível ler a cópia local do catálogo ({err}). Use Atualizar para obtê-lo de novo."
            )),
            (None, Some(CatalogFreshness::Unavailable { .. }), Some(snap)) => Some(format!(
                "Serviço do Idle Hub indisponível. Exibindo a última lista salva neste Mac (confirmada {}); ela pode estar desatualizada.",
                format_elapsed_since(snap.checked_at, now)
            )),
            (None, Some(CatalogFreshness::Unavailable { reason }), None) => Some(format!(
                "O catálogo ainda não foi obtido e o serviço do Idle Hub está indisponível ({reason}). Tente Atualizar quando a conexão voltar."
            )),
            _ => None,
        };

        let scroll_bounds = controls.scroll_view.bounds();
        let doc_w = scroll_bounds.size.width.max(520.0);
        let doc_view = FlippedView::new_with_frame(
            mtm,
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(doc_w, 200.0)),
        );
        let inner_w = (doc_w - theme::SPACE_6 * 2.0).clamp(380.0, 900.0);
        let pad_x = ((doc_w - inner_w) / 2.0).max(theme::SPACE_6).floor();
        let mut y = theme::SPACE_4;

        if let Some(text) = &notice {
            let (notice_box, notice_label) = make_notice(
                mtm,
                NSRect::new(NSPoint::new(pad_x, y), NSSize::new(inner_w, NOTICE_HEIGHT)),
                Tone::Warning,
            );
            notice_label.setStringValue(&NSString::from_str(text));
            doc_view.addSubview(&notice_box);
            y += NOTICE_HEIGHT + theme::SPACE_4;
        }

        // Ranking mensal completo do TopIdle, sempre visível no catálogo.
        let ranking_button = self.make_button(
            mtm,
            "Ranking mensal do TopIdle",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(openTopIdleRanking:),
            -1,
        );
        let ranking_w = ranking_button.fitting_width();
        ranking_button.setFrame(NSRect::new(
            NSPoint::new(pad_x, y),
            NSSize::new(ranking_w, theme::CONTROL_HEIGHT),
        ));
        ranking_button.setToolTip(Some(&NSString::from_str(&format!(
            "Abrir o ranking mensal completo no painel lateral; ⌘+clique abre no navegador padrão ({TOPIDLE_RANKING_URL})"
        ))));
        ranking_button.setAccessibilityHelp(Some(ns_string!(
            "Abrir o ranking mensal do TopIdle no painel. Comando e clique abrem no navegador padrão."
        )));
        doc_view.addSubview(&ranking_button);
        let ranking_hint = make_label(
            mtm,
            "Abre no painel ao lado do jogo; ⌘+clique abre no navegador. Votos são confirmados no TopIdle.",
            NSRect::new(
                NSPoint::new(
                    pad_x + ranking_w + theme::SPACE_3,
                    y + (theme::CONTROL_HEIGHT - Type::Caption.line_height()) / 2.0,
                ),
                NSSize::new(
                    (inner_w - ranking_w - theme::SPACE_3).max(120.0),
                    Type::Caption.line_height(),
                ),
            ),
            Type::Caption,
            theme::TEXT_SECONDARY,
        );
        ranking_hint.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        doc_view.addSubview(&ranking_hint);
        y += theme::CONTROL_HEIGHT + theme::SPACE_4;

        let mut cards = Vec::new();
        if let Some(snap) = &snapshot {
            // Ficha do jogo (`p-4 rounded-lg`): à esquerda nome, categoria, URL, estado e notas;
            // à direita as ações e o uso de sessões.
            let card_pad = theme::SPACE_4;
            let actions_w = 40.0 * theme::SPACE_1;
            let text_w = (inner_w - 2.0 * card_pad - actions_w - theme::SPACE_4).max(220.0);
            let caption = Type::Caption.line_height();
            for (index, game) in snap.catalog.games.iter().enumerate() {
                let notes_lines = estimate_wrapped_lines(&game.compatibility.notes, text_w, 4);
                let text_h = Type::Heading.line_height()
                    + theme::SPACE_1
                    + 2.0 * caption
                    + theme::SPACE_1
                    + Type::Label.line_height()
                    + if notes_lines > 0 {
                        theme::SPACE_1 + notes_lines as f64 * caption
                    } else {
                        0.0
                    };
                let actions_h =
                    2.0 * theme::CONTROL_HEIGHT + theme::SPACE_2 + caption + theme::SPACE_2;
                let card_h = 2.0 * card_pad + text_h.max(actions_h);
                let card = make_card(
                    mtm,
                    NSRect::new(NSPoint::new(pad_x, y), NSSize::new(inner_w, card_h)),
                    theme::RADIUS_LG,
                );
                doc_view.addSubview(&card);

                // Conteúdo posicionado na doc view invertida (de cima para baixo).
                let left = pad_x + card_pad;
                let mut line_y = y + card_pad;
                let name_label = make_label(
                    mtm,
                    &game.name,
                    NSRect::new(
                        NSPoint::new(left, line_y),
                        NSSize::new(text_w, Type::Heading.line_height()),
                    ),
                    Type::Heading,
                    theme::TEXT_PRIMARY,
                );
                name_label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                doc_view.addSubview(&name_label);
                line_y += Type::Heading.line_height() + theme::SPACE_1;

                let category_label = make_label(
                    mtm,
                    &game.category,
                    NSRect::new(NSPoint::new(left, line_y), NSSize::new(text_w, caption)),
                    Type::Caption,
                    theme::TEXT_SECONDARY,
                );
                doc_view.addSubview(&category_label);
                line_y += caption;

                let url_label = make_label(
                    mtm,
                    &game.url,
                    NSRect::new(NSPoint::new(left, line_y), NSSize::new(text_w, caption)),
                    Type::Caption,
                    theme::ACCENT_TEXT,
                );
                url_label.setSelectable(true);
                url_label.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
                url_label.setToolTip(Some(ns_string!("URL oficial do jogo")));
                doc_view.addSubview(&url_label);
                line_y += caption + theme::SPACE_1;

                let status_color = match game.compatibility.status {
                    CompatibilityStatus::Compativel => Tone::Success.text(),
                    CompatibilityStatus::ComRestricoes => Tone::Warning.text(),
                    CompatibilityStatus::Incompativel => Tone::Danger.text(),
                    CompatibilityStatus::NaoTestado | CompatibilityStatus::Unknown => {
                        theme::TEXT_SECONDARY
                    }
                };
                let status_label = make_label(
                    mtm,
                    &format!("● {}", game.compatibility.summary()),
                    NSRect::new(
                        NSPoint::new(left, line_y),
                        NSSize::new(text_w, Type::Label.line_height()),
                    ),
                    Type::Label,
                    status_color,
                );
                doc_view.addSubview(&status_label);
                line_y += Type::Label.line_height() + theme::SPACE_1;

                if notes_lines > 0 {
                    let notes_label = make_wrapping_label(
                        mtm,
                        &game.compatibility.notes,
                        NSRect::new(
                            NSPoint::new(left, line_y),
                            NSSize::new(text_w, notes_lines as f64 * caption),
                        ),
                        Type::Caption,
                        theme::TEXT_SECONDARY,
                    );
                    notes_label.setToolTip(Some(&NSString::from_str(&game.compatibility.notes)));
                    doc_view.addSubview(&notes_label);
                }

                let right = pad_x + inner_w - card_pad - actions_w;
                let mut action_y = y + card_pad;
                let add_button = self.make_button(
                    mtm,
                    "Adicionar conta",
                    NSRect::new(
                        NSPoint::new(right, action_y),
                        NSSize::new(actions_w, theme::CONTROL_HEIGHT),
                    ),
                    ButtonStyle::Primary,
                    sel!(addAccountFromCatalog:),
                    index as isize,
                );
                action_y += theme::CONTROL_HEIGHT + theme::SPACE_2;
                add_button.setToolTip(Some(&NSString::from_str(&format!(
                    "Abrir uma nova aba de {} com a URL oficial",
                    game.name
                ))));
                doc_view.addSubview(&add_button);

                let active = active_counts.get(index).copied().unwrap_or(0);
                let at_limit = active >= MAX_CONCURRENT_SESSIONS_PER_GAME;
                let usage_text = if at_limit {
                    format!("{active}/{MAX_CONCURRENT_SESSIONS_PER_GAME} ativas · limite atingido")
                } else {
                    format!("{active}/{MAX_CONCURRENT_SESSIONS_PER_GAME} sessões ativas")
                };
                let usage_color = if at_limit {
                    Tone::Warning.text()
                } else {
                    theme::TEXT_SECONDARY
                };
                let usage_label = make_label(
                    mtm,
                    &usage_text,
                    NSRect::new(
                        NSPoint::new(right - theme::SPACE_8, action_y),
                        NSSize::new(actions_w + theme::SPACE_8, caption),
                    ),
                    Type::Caption,
                    usage_color,
                );
                usage_label.setAlignment(NSTextAlignment::Right);
                doc_view.addSubview(&usage_label);
                action_y += caption + theme::SPACE_2;

                let actions = game.card_actions();
                if actions.topidle_vote_url.is_some() {
                    let vote_button = self.make_button(
                        mtm,
                        "Votar no TopIdle",
                        NSRect::new(
                            NSPoint::new(right, action_y),
                            NSSize::new(actions_w, theme::CONTROL_HEIGHT),
                        ),
                        ButtonStyle::Bordered,
                        sel!(voteOnTopIdleFromCatalog:),
                        index as isize,
                    );
                    vote_button.setToolTip(Some(&NSString::from_str(&format!(
                        "Abrir a votação de {} no painel; ⌘+clique abre no navegador padrão",
                        game.name
                    ))));
                    vote_button.setAccessibilityLabel(Some(&NSString::from_str(&format!(
                        "Votar em {} no TopIdle",
                        game.name
                    ))));
                    vote_button.setAccessibilityHelp(Some(&NSString::from_str(&format!(
                        "Abrir a votação de {} no painel. Comando e clique abrem no navegador padrão.",
                        game.name
                    ))));
                    doc_view.addSubview(&vote_button);
                }

                cards.push(actions);
                y += card_h + theme::SPACE_3;
            }
        } else if read_error.is_none() && notice.is_none() {
            let empty_label = make_label(
                mtm,
                if refreshing {
                    "Buscando o catálogo no serviço do Idle Hub…"
                } else {
                    "Nenhum catálogo disponível ainda. Use Atualizar."
                },
                NSRect::new(
                    NSPoint::new(pad_x, y),
                    NSSize::new(inner_w, Type::Body.line_height()),
                ),
                Type::Body,
                theme::TEXT_SECONDARY,
            );
            doc_view.addSubview(&empty_label);
            y += Type::Body.line_height() + theme::SPACE_3;
        }

        let final_h = (y + theme::SPACE_3).max(scroll_bounds.size.height);
        doc_view.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(doc_w, final_h),
        ));
        controls.scroll_view.setDocumentView(Some(&doc_view));
        *self.ivars().catalog_cards.borrow_mut() = cards;
    }

    fn catalog_status_json(&self) -> Value {
        let snapshot = {
            let guard = self.ivars().context.borrow();
            guard.as_ref().map(|ctx| ctx.hub.catalog_snapshot())
        };
        let state = self.ivars().catalog_state.borrow();
        let freshness = match &state.freshness {
            None => json!(null),
            Some(CatalogFreshness::Current) => json!("current"),
            Some(CatalogFreshness::Unavailable { .. }) => json!("unavailable"),
        };
        let unavailable_reason = match &state.freshness {
            Some(CatalogFreshness::Unavailable { reason }) => Some(reason.clone()),
            _ => None,
        };
        let (snapshot_json, read_error) = match snapshot {
            Some(Ok(Some(snap))) => (
                json!({
                    "version": snap.catalog.version,
                    "etag": snap.etag,
                    "fetched_at": snap.fetched_at,
                    "checked_at": snap.checked_at,
                    "games": snap.catalog.games.iter().map(|g| json!({
                        "id": g.id,
                        "name": g.name,
                        "category": g.category,
                        "url": g.url,
                        "compatibility": g.compatibility.status,
                        "topidle_vote_url": g.topidle_vote_url(),
                    })).collect::<Vec<_>>(),
                }),
                None,
            ),
            Some(Ok(None)) | None => (json!(null), None),
            Some(Err(err)) => (json!(null), Some(err.to_string())),
        };
        json!({
            "refreshing": state.refreshing,
            "freshness": freshness,
            "unavailable_reason": unavailable_reason,
            "snapshot": snapshot_json,
            "read_error": read_error,
            "service_hub_url": self.ivars().activation.borrow().service_hub_url(),
            "topidle_ranking_url": TOPIDLE_RANKING_URL,
        })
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
        if !self.activation_allows_games() {
            return Err(
                "Este Mac precisa estar vinculado ao Idle Hub antes de alternar a visualização."
                    .into(),
            );
        }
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
            self.ivars().overlay.set(MainOverlay::None);
        }
        if updated != ViewMode::Grid {
            self.deactivate_input_sync("Sincronização encerrada ao sair do modo Grade.");
        } else {
            self.reconcile_input_sync();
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
        if !self.activation_allows_games() {
            return Ok(None);
        }
        let selected = {
            let mut guard = self.ivars().context.borrow_mut();
            let Some(ctx) = guard.as_mut() else {
                return Ok(None);
            };
            ctx.hub
                .select_account_by_slot(slot_index)
                .map_err(|err| err.to_string())?
        };
        if let Some(account) = &selected {
            self.show_selected_account(account);
        }
        Ok(selected)
    }

    fn select_adjacent_account(&self, forward: bool) -> Result<Option<AccountProfile>, String> {
        if !self.activation_allows_games() {
            return Ok(None);
        }
        let selected = {
            let mut guard = self.ivars().context.borrow_mut();
            let Some(ctx) = guard.as_mut() else {
                return Ok(None);
            };
            ctx.hub
                .select_adjacent_account(forward)
                .map_err(|err| err.to_string())?
        };
        if let Some(account) = &selected {
            self.show_selected_account(account);
        }
        Ok(selected)
    }

    /// Seleciona o grupo pelo cabeçalho (lista ou trilho). Com sessão ativa, foca a mais
    /// recente do grupo ou a primeira; sem sessão, só o grupo muda e ⌘1–⌘4 ficam sem destino.
    fn select_group(&self, group_id: Uuid) -> Result<Option<AccountProfile>, String> {
        if !self.activation_allows_games() {
            return Err(
                "Este Mac precisa ser vinculado à sua conta do Idle Hub antes de abrir jogos."
                    .into(),
            );
        }
        let focused = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard.as_mut().ok_or("RuntimeContext indisponível")?;
            ctx.hub
                .select_group(group_id)
                .map_err(|err| err.to_string())?
        };
        match &focused {
            Some(account) => self.show_selected_account(account),
            None => {
                self.reconcile_input_sync();
                self.sync_view_mode_controls();
                self.rebuild_sidebar();
                self.relayout_views();
                self.rebuild_status_menu();
                self.update_window_title();
            }
        }
        Ok(focused)
    }

    /// Mostra a conta recém-selecionada no hub: cria a WebView se preciso e atualiza a janela.
    fn show_selected_account(&self, account: &AccountProfile) {
        let mtm = MainThreadMarker::from(self);
        let (game_name, policy) = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            (
                ctx.hub
                    .group_name_for_account(account.id)
                    .unwrap_or_else(|_| "Jogo".to_string()),
                ctx.config.scheduling_policy,
            )
        };
        *self.ivars().sidebar_notice.borrow_mut() = None;
        self.set_new_tab_error(None);
        self.create_webview_for_account(mtm, account, &game_name, policy);
        self.ivars().overlay.set(MainOverlay::None);
        self.reconcile_input_sync();
        self.sync_activity_assertion();
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.relayout_views();
        self.rebuild_status_menu();
        self.update_window_title();
        self.focus_active_surface();
    }

    /// Muda o estado da barra lateral; só os frames mudam, as sessões continuam as mesmas.
    fn update_sidebar_state(
        &self,
        change: impl FnOnce(SidebarState) -> SidebarState,
    ) -> Result<SidebarState, String> {
        let responder = self.describe_first_responder();
        let had_sidebar_focus = ["sidebar_", "rail_", "group:", "account:"]
            .iter()
            .any(|prefix| responder.starts_with(prefix));
        let updated = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard.as_mut().ok_or("RuntimeContext indisponível")?;
            let next = change(ctx.hub.sidebar_state());
            ctx.hub
                .set_sidebar_state(next)
                .map_err(|err| err.to_string())?
        };
        self.relayout_views();
        self.sync_view_mode_controls();
        self.sync_top_bar();
        // Quem alternou pelo teclado continua no controle equivalente do novo estado.
        if had_sidebar_focus {
            if let (Some(window), Some(target)) = (
                self.ivars().window.get(),
                self.sidebar_toggle_control(updated.mode),
            ) {
                let _ = window.makeFirstResponder(Some(&target));
            }
        }
        Ok(updated)
    }

    fn open_new_tab_panel(&self, prefill_group_id: Option<Uuid>) {
        let prefill = prefill_group_id.and_then(|gid| {
            let guard = self.ivars().context.borrow();
            guard
                .as_ref()
                .and_then(|ctx| ctx.hub.group_prefill(gid).ok().flatten())
        });
        self.open_new_tab_panel_with(prefill);
    }

    /// Fluxo normal de nova aba, opcionalmente com URL e jogo já preenchidos
    /// (conta extra de um grupo ou **Adicionar conta** no catálogo).
    fn open_new_tab_panel_with(&self, prefill: Option<NewTabPrefill>) {
        if !self.activation_allows_games() {
            self.relayout_views();
            self.focus_active_surface();
            return;
        }

        if let Some(controls) = self.ivars().new_tab_controls.get() {
            if let Some(prefill) = prefill {
                controls
                    .url_field
                    .setStringValue(&NSString::from_str(&prefill.url));
                controls
                    .game_name_field
                    .setStringValue(&NSString::from_str(&prefill.game_name));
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
        self.ivars().overlay.set(MainOverlay::NewTab);
        self.sync_view_mode_controls();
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
                self.ivars().overlay.set(MainOverlay::None);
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
        if !self.activation_allows_games() {
            return Err(
                "Este Mac precisa ser vinculado à sua conta do Idle Hub antes de abrir jogos."
                    .into(),
            );
        }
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
                self.create_webview_for_account(mtm, &account, &group.name, policy);
                self.ivars().overlay.set(MainOverlay::None);
                self.sync_activity_assertion();
                self.reconcile_pokeafk_visibility();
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
        if !self.activation_allows_games() {
            return Err(
                "Este Mac precisa ser vinculado à sua conta do Idle Hub antes de abrir jogos."
                    .into(),
            );
        }
        let outcome = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard.as_mut().expect("RuntimeContext indisponível");
            ctx.hub.select_account(account_id)
        };

        match outcome {
            Ok(SelectOutcome::Focused(account)) | Ok(SelectOutcome::Activated(account)) => {
                self.show_selected_account(&account);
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
        let cancel_actions = self
            .ivars()
            .recovery
            .borrow_mut()
            .on_session_closed(account_id, unix_now());
        self.execute_recovery_actions(cancel_actions);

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
                        if self.ivars().overlay.get() == MainOverlay::NewTab {
                            self.ivars().overlay.set(MainOverlay::None);
                        }
                    }
                    None => {
                        if !self.ivars().overlay.get().is_info_panel() {
                            self.open_new_tab_panel(None);
                        }
                    }
                }
                self.sync_activity_assertion();
                self.reconcile_pokeafk_visibility();
                self.sync_view_mode_controls();
                self.rebuild_sidebar();
                self.rebuild_info_panel();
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
        // O login do cofre sai antes da conta: se as Chaves do macOS falharem, a conta fica
        // e nenhum login órfão sobra no Keychain.
        let vault_result = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard.as_mut().expect("RuntimeContext indisponível");
            ctx.login_vault.delete(account_id)
        };
        if let Err(err) = vault_result {
            let message = format!(
                "O perfil não foi removido: falha ao excluir o login salvo desta conta ({err})."
            );
            *self.ivars().sidebar_notice.borrow_mut() = Some(message.clone());
            self.rebuild_sidebar();
            return Err(message);
        }

        let cancel_actions = self
            .ivars()
            .recovery
            .borrow_mut()
            .on_session_deleted(account_id);
        self.execute_recovery_actions(cancel_actions);

        let outcome = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard.as_mut().expect("RuntimeContext indisponível");
            ctx.hub.delete_account(account_id)
        };

        match outcome {
            Ok(deleted) => {
                self.destroy_webview(account_id);
                self.forget_account_extensions(account_id);
                // O WebKit não remove um store em uso: o painel de votação desta conta fecha antes.
                if self.panel_topidle_account() == Some(account_id) {
                    self.close_live_panel();
                }
                self.ivars()
                    .pokeafk_state
                    .borrow_mut()
                    .live_hunt_tracker
                    .clear_account(account_id);
                for store in [
                    deleted.deleted_account.data_store_uuid,
                    crate::topidle::topidle_data_store_uuid_for_account(account_id),
                ] {
                    remove_data_store(mtm, store, DATA_STORE_REMOVAL_ATTEMPTS);
                }

                *self.ivars().sidebar_notice.borrow_mut() = None;
                if self.ivars().login_account_id.get() == Some(account_id) {
                    self.reset_login_panel();
                    if self.ivars().overlay.get() == MainOverlay::Login {
                        self.ivars().overlay.set(MainOverlay::None);
                    }
                }
                match deleted.next_selected {
                    Some(_) => {
                        if self.ivars().overlay.get() == MainOverlay::NewTab {
                            self.ivars().overlay.set(MainOverlay::None);
                        }
                    }
                    None => {
                        if !self.ivars().overlay.get().is_info_panel() {
                            self.open_new_tab_panel(None);
                        }
                    }
                }
                self.sync_activity_assertion();
                self.reconcile_pokeafk_visibility();
                self.sync_view_mode_controls();
                self.rebuild_sidebar();
                self.rebuild_info_panel();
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

        if !self.activation_allows_games() {
            if let Some(controls) = self.ivars().activation_controls.get() {
                let _ = window.makeFirstResponder(Some(&controls.hub_url_field));
            }
        } else if self.ivars().overlay.get() == MainOverlay::NewTab {
            if let Some(controls) = self.ivars().new_tab_controls.get() {
                // Vindo do catálogo, URL e jogo já estão preenchidos: foco no nome da conta.
                let field = if controls.url_field.stringValue().length() > 0 {
                    &controls.account_name_field
                } else {
                    &controls.url_field
                };
                let _ = window.makeFirstResponder(Some(field));
            }
        } else if self.ivars().overlay.get() == MainOverlay::History {
            if let Some(controls) = self.ivars().history_controls.get() {
                let _ = window.makeFirstResponder(Some(&controls.close_button));
            }
        } else if self.ivars().overlay.get() == MainOverlay::Catalog {
            if let Some(controls) = self.ivars().catalog_controls.get() {
                let _ = window.makeFirstResponder(Some(&controls.close_button));
            }
        } else if self.ivars().overlay.get() == MainOverlay::Login {
            if let Some(controls) = self.ivars().login_controls.get() {
                let _ = window.makeFirstResponder(Some(&controls.username_field));
            }
        } else if self.ivars().overlay.get() == MainOverlay::Settings {
            if let Some(controls) = self.ivars().settings_controls.get() {
                let _ = window.makeFirstResponder(Some(&controls.close_button));
            }
        } else if self.ivars().overlay.get() == MainOverlay::PokeAfk {
            if let Some(controls) = self.ivars().pokeafk_hub.get() {
                let _ = window.makeFirstResponder(Some(&controls.webview));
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
        let showing_history = self.ivars().overlay.get() == MainOverlay::History;
        let showing_catalog = self.ivars().overlay.get() == MainOverlay::Catalog;
        let showing_settings = self.ivars().overlay.get() == MainOverlay::Settings;
        let (attention_count, reconnecting_count) = {
            let rec = self.ivars().recovery.borrow();
            (rec.attention_count(), rec.reconnecting_count())
        };

        if let Some(sidebar) = self.ivars().top_bar_controls.get() {
            let selected = if mode == ViewMode::Focus { 0 } else { 1 };
            sidebar.mode_control.update_selection(selected);
            sidebar
                .history_button
                .set_panel_state(showing_history, attention_count);
            if reconnecting_count > 0 && attention_count == 0 {
                let help = format!("{reconnecting_count} sessões reconectando. Comando Y.");
                sidebar
                    .history_button
                    .setAccessibilityHelp(Some(&NSString::from_str(&help)));
                sidebar
                    .history_button
                    .setToolTip(Some(&NSString::from_str(&help)));
            } else {
                sidebar
                    .history_button
                    .setAccessibilityHelp(Some(ns_string!("Comando Y")));
                sidebar.history_button.setToolTip(Some(ns_string!(
                    "Ver estado das sessões e histórico local (⌘Y)"
                )));
            }
            sidebar.catalog_button.set_panel_state(showing_catalog, 0);
            sidebar
                .live_button
                .set_panel_state(self.ivars().showing_live_panel.get(), 0);
            sidebar
                .pokeafk_button
                .set_panel_state(self.is_pokeafk_hub_open(), 0);
            sidebar.settings_button.set_panel_state(showing_settings, 0);
        }

        if let Some(menus) = self.ivars().menu_controls.get() {
            let has_pokeafk = self.has_pokeafk_accounts();
            menus.pokeafk_item.setHidden(!has_pokeafk);
            menus.hunt_monitor_item.setHidden(!has_pokeafk);
            menus
                .hunt_monitor_item
                .setState(if self.is_hunt_monitor_open() {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
            menus.pokeafk_item.setState(if self.is_pokeafk_hub_open() {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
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
            menus.history_item.setState(if showing_history {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            menus.catalog_item.setState(if showing_catalog {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            menus
                .live_item
                .setState(if self.ivars().showing_live_panel.get() {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
            menus.settings_item.setState(if showing_settings {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            let sync_active = self.ivars().input_sync.borrow().is_active();
            menus.sync_controls_item.setState(if sync_active {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            menus.sync_controls_item.setTitle(if sync_active {
                ns_string!("Desativar sincronização (⇆)")
            } else {
                ns_string!("Sincronizar controles (⇆)")
            });

            let sidebar_state = self.sidebar_state();
            menus
                .sidebar_toggle_item
                .setTitle(if sidebar_state.mode == SidebarMode::Hidden {
                    ns_string!("Mostrar barra lateral")
                } else {
                    ns_string!("Ocultar barra lateral")
                });
            menus.sidebar_compact_item.setTitle(
                if sidebar_state.mode == SidebarMode::Compact
                    || (sidebar_state.mode == SidebarMode::Hidden
                        && sidebar_state.last_visible == SidebarMode::Compact)
                {
                    ns_string!("Expandir barra lateral")
                } else {
                    ns_string!("Compactar barra lateral")
                },
            );

            // ⌘1–⌘4 seguem o grupo atual, não o preenchimento da Grade.
            let (active_accounts, selected_id, slots) = {
                let guard = self.ivars().context.borrow();
                match guard.as_ref() {
                    Some(ctx) => (
                        ctx.hub.active_accounts().unwrap_or_default(),
                        ctx.hub.selected_account_id(),
                        ctx.hub.shortcut_account_ids().unwrap_or_default(),
                    ),
                    None => (Vec::new(), None, Vec::new()),
                }
            };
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
        if !self.activation_allows_games() {
            "activation"
        } else {
            match (self.ivars().overlay.get(), self.ivars().view_mode.get()) {
                (MainOverlay::NewTab, _) => "new_tab",
                (MainOverlay::History, _) => "history",
                (MainOverlay::Catalog, _) => "catalog",
                (MainOverlay::Login, _) => "login_vault",
                (MainOverlay::Settings, _) => "settings",
                (MainOverlay::PokeAfk, _) => "pokeafk_hub",
                (MainOverlay::None, ViewMode::Focus) => "game",
                (MainOverlay::None, ViewMode::Grid) => "grid",
            }
        }
    }

    fn relayout_views(&self) {
        self.layout_views();
        // Modo, barra, painel ou janela mudaram: a leitura de RAM pode ter entrado ou saído
        // de vista.
        self.sync_memory_sampling();
    }

    fn layout_views(&self) {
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
        let history = self.ivars().history_controls.get();
        let catalog = self.ivars().catalog_controls.get();
        let login = self.ivars().login_controls.get();
        let activation_controls = self.ivars().activation_controls.get();

        self.layout_main_area_and_live_panel(main_area);
        let bounds = main_area.bounds();
        game_container.setFrame(bounds);
        grid_backdrop.setFrame(game_container.bounds());
        new_tab.overlay.setFrame(bounds);
        if let Some(act) = activation_controls {
            act.overlay.setFrame(bounds);
            act.card.setFrame(centered_card_rect(
                bounds,
                ACTIVATION_CARD_WIDTH,
                ACTIVATION_CARD_HEIGHT,
            ));
        }
        if let Some(hist) = history {
            hist.overlay.setFrame(bounds);
            let w = bounds.size.width.max(400.0);
            let h = bounds.size.height.max(300.0);
            let header_h = 68.0;
            let notif_h = 46.0;
            hist.header_bar.setFrame(NSRect::new(
                NSPoint::new(0.0, h - header_h),
                NSSize::new(w, header_h),
            ));
            hist.reevaluate_button.setFrame(NSRect::new(
                NSPoint::new(w - 266.0, 20.0),
                NSSize::new(134.0, 28.0),
            ));
            hist.close_button.setFrame(NSRect::new(
                NSPoint::new(w - 124.0, 20.0),
                NSSize::new(106.0, 28.0),
            ));
            hist.notification_banner.setFrame(NSRect::new(
                NSPoint::new(18.0, h - header_h - notif_h - 10.0),
                NSSize::new((w - 36.0).max(200.0), notif_h),
            ));
            hist.notification_label.setFrame(NSRect::new(
                NSPoint::new(12.0, 6.0),
                NSSize::new((w - 60.0).max(160.0), notif_h - 12.0),
            ));
            hist.scroll_view.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(w, (h - header_h - notif_h - 22.0).max(120.0)),
            ));
        }

        if let Some(cat) = catalog {
            layout_catalog_panel(cat, bounds);
        }
        if let Some(login) = login {
            login.overlay.setFrame(bounds);
            login.card.setFrame(centered_card_rect(
                bounds,
                LOGIN_CARD_WIDTH,
                LOGIN_CARD_HEIGHT,
            ));
        }
        self.layout_settings_panel(bounds);
        if let Some(pk) = self.ivars().pokeafk_hub.get() {
            pk.main_overlay.setFrame(bounds);
        }

        new_tab.card.setFrame(centered_card_rect(
            bounds,
            NEW_TAB_CARD_WIDTH,
            NEW_TAB_CARD_HEIGHT,
        ));

        let (groups, active_accounts, selected_id, shortcut_ids) = {
            let guard = self.ivars().context.borrow();
            match guard.as_ref() {
                Some(ctx) => (
                    ctx.hub.sidebar_groups().unwrap_or_default(),
                    ctx.hub.active_accounts().unwrap_or_default(),
                    ctx.hub.selected_account_id(),
                    ctx.hub.shortcut_account_ids().unwrap_or_default(),
                ),
                None => (Vec::new(), Vec::new(), None, Vec::new()),
            }
        };

        let window_state = self.ivars().window_state.get();
        let activation_blocking = !self.activation_allows_games();
        let overlay = self.ivars().overlay.get();
        let view_mode = self.ivars().view_mode.get();

        // Fora de vista, o cofre não guarda senha revelada nem autenticação pendente.
        if overlay != MainOverlay::Login && self.ivars().login_account_id.get().is_some() {
            self.reset_login_panel();
        } else if window_state != WindowState::Visible {
            if self.ivars().pending_login_auth.borrow().is_some() {
                self.cancel_pending_login_auth();
                self.set_login_feedback(None);
            }
            if self.ivars().login_password_revealed.get() {
                self.hide_revealed_password();
                self.sync_login_panel_controls();
            }
        }

        let visibility_plan = compute_webview_visibility(
            window_state,
            activation_blocking || overlay != MainOverlay::None,
            view_mode,
            &active_accounts,
            selected_id,
        );

        let grid_ids = select_grid_account_ids(&active_accounts, selected_id);
        *self.ivars().grid_slot_account_ids.borrow_mut() = grid_ids.clone();

        let webviews = self.ivars().webviews.borrow();
        let has_active_game = !webviews.is_empty();
        new_tab.cancel_button.setHidden(!has_active_game);

        // Ativação pendente cobre tudo; senão, no máximo um painel cobre o jogo.
        let shown = if activation_blocking {
            None
        } else {
            Some(overlay)
        };
        if let Some(act) = activation_controls {
            act.overlay.setHidden(!activation_blocking);
        }
        let back_title = NSString::from_str(if has_active_game {
            "Voltar ao jogo"
        } else {
            "Nova aba"
        });
        new_tab
            .overlay
            .setHidden(shown != Some(MainOverlay::NewTab));
        if let Some(hist) = history {
            hist.overlay.setHidden(shown != Some(MainOverlay::History));
            hist.close_button.setTitle(&back_title);
        }
        if let Some(cat) = catalog {
            cat.overlay.setHidden(shown != Some(MainOverlay::Catalog));
            cat.close_button.setTitle(&back_title);
        }
        if let Some(login) = login {
            login.overlay.setHidden(shown != Some(MainOverlay::Login));
        }
        if let Some(settings_ctrl) = self.ivars().settings_controls.get() {
            settings_ctrl
                .overlay
                .setHidden(shown != Some(MainOverlay::Settings));
            settings_ctrl.close_button.setTitle(&back_title);
        }
        if let Some(pk) = self.ivars().pokeafk_hub.get() {
            pk.main_overlay
                .setHidden(shown != Some(MainOverlay::PokeAfk));
            if shown == Some(MainOverlay::PokeAfk) {
                self.sync_pokeafk_webview_host();
            }
        }

        let popouts = self.ivars().popout_windows.borrow();
        if shown != Some(MainOverlay::None) {
            game_container.setHidden(true);
            grid_backdrop.setHidden(true);
            for tile in grid_tiles {
                tile.hide();
            }
            for (id, entry) in webviews.iter() {
                if !popouts.contains_key(id) {
                    entry.webview.setHidden(true);
                }
            }
            return;
        }

        game_container.setHidden(false);

        match view_mode {
            ViewMode::Focus => {
                grid_backdrop.setHidden(true);
                for tile in grid_tiles {
                    tile.hide();
                }
                let full_bounds = game_container.bounds();
                for (id, entry) in webviews.iter() {
                    if popouts.contains_key(id) {
                        continue;
                    }
                    entry.webview.setFrame(full_bounds);
                    grid::round_game_corners(&entry.webview, false);
                    entry.webview.setHidden(visibility_plan.is_hidden(*id));
                }
            }
            ViewMode::Grid => {
                let window_is_visible = window_state == WindowState::Visible;
                let global_muted = self.current_app_settings().audio_mute_mode.mutes_games();
                grid_backdrop.setHidden(!window_is_visible);

                let groups_by_id: HashMap<Uuid, &crate::model::GameGroup> =
                    groups.iter().map(|g| (g.group.id, &g.group)).collect();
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

                // Oculta todas as WebViews fora da grade (ou todas se janela minimizada/oculta),
                // sem mexer nas que estão destacadas em janela pop-out.
                for (id, entry) in webviews.iter() {
                    if popouts.contains_key(id) {
                        continue;
                    }
                    if visibility_plan.is_hidden(*id) {
                        entry.webview.setHidden(true);
                    }
                }

                for (slot_idx, tile) in grid_tiles.iter().enumerate() {
                    let placed = grid_ids.get(slot_idx).and_then(|acc_id| {
                        Some((*acc_id, geoms.get(slot_idx)?, *accounts_by_id.get(acc_id)?))
                    });
                    let Some((acc_id, geom, account)) = placed else {
                        tile.hide();
                        continue;
                    };
                    let group = groups_by_id.get(&account.group_id);
                    let health = self.ivars().recovery.borrow().health_snapshot(acc_id);
                    let is_popped_out = popouts.contains_key(&acc_id);
                    // O rótulo ⌘N do quadro é o mesmo da barra lateral: só no grupo atual.
                    let shortcut = shortcut_ids
                        .iter()
                        .position(|id| *id == acc_id)
                        .map(|idx| format!("⌘{}", idx + 1));
                    let sync_role = self.ivars().input_sync.borrow().role_for(acc_id);
                    self.layout_grid_tile(
                        tile,
                        geom,
                        &TileInfo {
                            slot_index: slot_idx,
                            account,
                            game_name: group.map_or("Jogo", |g| g.name.as_str()),
                            group_key: group.map_or("", |g| g.group_key.as_str()),
                            selected: selected_id == Some(acc_id),
                            shortcut,
                            health: &health,
                            global_muted,
                            is_popped_out,
                            sync_role,
                        },
                        window_is_visible,
                    );
                    if !is_popped_out {
                        if let Some(entry) = webviews.get(&acc_id) {
                            entry.webview.setFrame(to_ns_rect(geom.webview_frame));
                            grid::round_game_corners(&entry.webview, true);
                            entry.webview.setHidden(visibility_plan.is_hidden(acc_id));
                        }
                    }
                }
            }
        }
        drop(popouts);
        drop(webviews);
        // Os ⤢ visíveis entram na ordem de Tab depois da barra lateral.
        self.link_key_views();
    }

    /// Divide a área à direita da sidebar entre jogos e painel de lives.
    ///
    /// Só altera frames: as `WKWebView`s dos jogos continuam na mesma hierarquia,
    /// sem recarregar nem encerrar sessões ao abrir ou fechar o painel.
    fn layout_main_area_and_live_panel(&self, main_area: &NSView) {
        let Some((main_x, available, height)) = self.layout_chrome() else {
            return;
        };
        let panel_width = self.live_panel_current_width();
        let show_panel = panel_width > 0.0;
        let main_width = if show_panel {
            available - panel_width - theme::BORDER_WIDTH
        } else {
            available
        };
        main_area.setFrame(NSRect::new(
            NSPoint::new(main_x, 0.0),
            NSSize::new(main_width, height),
        ));

        let Some(live) = self.ivars().live_panel_controls.get() else {
            return;
        };
        let side_mode = self.ivars().side_panel_mode.get();
        live.divider.setHidden(!show_panel);
        live.panel
            .setHidden(!(show_panel && side_mode == SidePanelMode::Live));
        let panel_rect = NSRect::new(
            NSPoint::new(main_x + main_width + theme::BORDER_WIDTH, 0.0),
            NSSize::new(panel_width, height),
        );
        if show_panel {
            live.divider.place(main_x + main_width, height, panel_width);
            if side_mode == SidePanelMode::Live {
                live.panel.setFrame(panel_rect);
            }
        }
        if let Some(pk) = self.ivars().pokeafk_hub.get() {
            let show_pk_side = show_panel && side_mode == SidePanelMode::PokeAfk;
            pk.side_container.setHidden(!show_pk_side);
            if show_pk_side {
                pk.side_container.setFrame(panel_rect);
                self.sync_pokeafk_webview_host();
            }
        }
    }

    fn update_window_title(&self) {
        let Some(window) = self.ivars().window.get() else {
            return;
        };
        let title = if !self.activation_allows_games() {
            if self.ivars().activation.borrow().state().is_revoked() {
                "Idle Hub — Vínculo revogado".to_string()
            } else {
                "Idle Hub — Vincular Mac".to_string()
            }
        } else if self.ivars().overlay.get() == MainOverlay::NewTab {
            "Idle Hub — Nova aba".to_string()
        } else if self.ivars().overlay.get() == MainOverlay::History {
            "Idle Hub — Histórico de sessões".to_string()
        } else if self.ivars().overlay.get() == MainOverlay::Catalog {
            "Idle Hub — Catálogo de jogos".to_string()
        } else if self.ivars().overlay.get() == MainOverlay::Login {
            "Idle Hub — Cofre de login".to_string()
        } else if self.ivars().overlay.get() == MainOverlay::Settings {
            "Idle Hub — Ajustes".to_string()
        } else if self.ivars().overlay.get() == MainOverlay::PokeAfk {
            "Idle Hub — Central pokeAFK".to_string()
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
        self.sync_top_bar();
    }

    /// `--no-activate-for-testing`: a suíte não pode tirar o foco de quem usa o Mac.
    pub(super) fn no_activate_for_testing(&self) -> bool {
        self.ivars()
            .context
            .borrow()
            .as_ref()
            .is_some_and(|ctx| ctx.config.no_activate_for_testing)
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
                self.sync_popout_windows_visibility(WindowState::Visible);
                if self.no_activate_for_testing() {
                    // Só suítes locais: mostra a janela sem ativar o app; o teclado e a janela da
                    // frente continuam com quem está usando o Mac.
                    window.orderFront(None);
                } else {
                    window.makeKeyAndOrderFront(None);
                    let app = NSApplication::sharedApplication(mtm);
                    #[allow(deprecated)]
                    app.activateIgnoringOtherApps(true);
                }
                self.rebuild_status_menu();
                self.focus_active_surface();
            }
            WindowState::Minimized => {
                // Diretriz #260 / #262: ao minimizar, aplicar setHidden(true) nas WKWebViews mantendo sessões ativas.
                self.ivars().window_state.set(state);
                self.sync_popout_windows_visibility(WindowState::Minimized);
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
                self.sync_popout_windows_visibility(WindowState::Hidden);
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
        let event = key_event(window, NSEventType::KeyDown, key, modifiers)?;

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

    /// Põe na fila do app as teclas reais (keyDown e keyUp): passam pelos atalhos do menu e
    /// depois pelo first responder, como uma tecla do usuário. A resposta sai antes.
    fn post_key(&self, key: &str, modifiers: &[String]) -> Result<(), String> {
        let mtm = MainThreadMarker::from(self);
        let window = self.ivars().window.get().ok_or("janela indisponível")?;
        let app = NSApplication::sharedApplication(mtm);
        window.makeKeyWindow();
        for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
            app.postEvent_atStart(&*key_event(window, kind, key, modifiers)?, false);
        }
        Ok(())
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

        if let Some(panel) = self.ivars().live_panel_controls.get() {
            if matches_view(&panel.url_field) {
                return "panel_url_field".to_string();
            }
            if matches_view(&panel.channel_button) {
                return "panel_channel_button".to_string();
            }
            if matches_view(&panel.play_button) {
                return "panel_play_button".to_string();
            }
            if matches_view(&panel.browser_button) {
                return "panel_browser_button".to_string();
            }
            if matches_view(&panel.close_button) {
                return "panel_close_button".to_string();
            }
            if matches_view(&panel.divider) {
                return "panel_divider".to_string();
            }
        }

        if let Some(act) = self.ivars().activation_controls.get() {
            if matches_view(&act.hub_url_field) {
                return "activation_hub_url_field".to_string();
            }
            if matches_view(&act.device_name_field) {
                return "activation_device_name_field".to_string();
            }
            if matches_view(&act.link_button) {
                return "activation_link_button".to_string();
            }
            if matches_view(&act.cancel_button) {
                return "activation_cancel_button".to_string();
            }
        }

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

        if let Some(name) = self.describe_chrome_responder(&matches_view) {
            return name;
        }

        if let Some(cat) = self.ivars().catalog_controls.get() {
            if matches_view(&cat.close_button) {
                return "catalog_close_button".to_string();
            }
            if matches_view(&cat.refresh_button) {
                return "catalog_refresh_button".to_string();
            }
        }

        if let Some(hist) = self.ivars().history_controls.get() {
            if matches_view(&hist.close_button) {
                return "history_close_button".to_string();
            }
            if matches_view(&hist.reevaluate_button) {
                return "history_reevaluate_button".to_string();
            }
        }

        if let Some(login) = self.ivars().login_controls.get() {
            if matches_view(&login.username_field) {
                return "login_username_field".to_string();
            }
            if matches_view(&login.password_field) {
                return "login_password_field".to_string();
            }
            if matches_view(&login.reveal_button) {
                return "login_reveal_button".to_string();
            }
            if matches_view(&login.copy_button) {
                return "login_copy_button".to_string();
            }
            if matches_view(&login.note_field) {
                return "login_note_field".to_string();
            }
            if matches_view(&login.delete_button) {
                return "login_delete_button".to_string();
            }
            if matches_view(&login.close_button) {
                return "login_close_button".to_string();
            }
            if matches_view(&login.save_button) {
                return "login_save_button".to_string();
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

        describe_key_view_chain(&nt.url_field, identify)
    }

    /// Ordem do Tab no cabeçalho do painel lateral, a partir do campo do canal.
    fn describe_live_panel_key_view_chain(&self) -> Vec<String> {
        let Some(panel) = self.ivars().live_panel_controls.get() else {
            return Vec::new();
        };
        let named: [(&NSView, &str); 6] = [
            (&panel.url_field, "url_field"),
            (&panel.channel_button, "channel_button"),
            (&panel.play_button, "play_button"),
            (&panel.browser_button, "browser_button"),
            (&panel.close_button, "close_button"),
            (&panel.divider, "divider"),
        ];
        describe_key_view_chain(&panel.url_field, |view| {
            named
                .iter()
                .find(|(candidate, _)| std::ptr::eq(*candidate, view))
                .map_or("other", |(_, name)| name)
                .to_string()
        })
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

    /// Preenche o link do painel de lives e aciona **Abrir canal**, **Assistir**
    /// (com ⌘ quando `target` é o navegador) ou, sem `view`, **Abrir no
    /// navegador**, como o usuário faria.
    fn run_live_panel_action(
        &self,
        url: &str,
        view: Option<LiveView>,
        target: PanelTarget,
    ) -> ControlResponse {
        if !self.ivars().showing_live_panel.get() {
            self.open_live_panel();
        }
        let Some(controls) = self.ivars().live_panel_controls.get() else {
            return ControlResponse::err("painel de lives indisponível");
        };
        controls.url_field.setStringValue(&NSString::from_str(url));
        match view {
            Some(view) => self.show_live_from_field(view, target),
            None => self.open_panel_page_in_browser(),
        }
        ControlResponse::ok(json!({
            "live_status": controls.status_label.stringValue().to_string(),
            "status": self.build_status_json(),
        }))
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
            ControlCommand::OpenHistoryPanel => {
                self.open_history_panel();
                let _ = envelope
                    .reply_tx
                    .send(ControlResponse::ok(self.build_status_json()));
            }
            ControlCommand::CloseHistoryPanel => {
                self.close_history_panel();
                let _ = envelope
                    .reply_tx
                    .send(ControlResponse::ok(self.build_status_json()));
            }
            ControlCommand::OpenCatalogPanel => {
                self.open_catalog_panel();
                let _ = envelope
                    .reply_tx
                    .send(ControlResponse::ok(self.build_status_json()));
            }
            ControlCommand::OpenLivePanel => {
                if !self.ivars().showing_live_panel.get() {
                    self.open_live_panel();
                }
                let _ = envelope
                    .reply_tx
                    .send(ControlResponse::ok(self.build_status_json()));
            }
            ControlCommand::CloseCatalogPanel => {
                self.close_catalog_panel();
                let _ = envelope
                    .reply_tx
                    .send(ControlResponse::ok(self.build_status_json()));
            }
            ControlCommand::OpenLiveChannelPage { url, in_browser } => {
                let reply = self.run_live_panel_action(
                    &url,
                    Some(LiveView::Page),
                    PanelTarget::from_in_browser(in_browser),
                );
                let _ = envelope.reply_tx.send(reply);
            }
            ControlCommand::PlayLiveChannel { url, in_browser } => {
                let reply = self.run_live_panel_action(
                    &url,
                    Some(LiveView::Player),
                    PanelTarget::from_in_browser(in_browser),
                );
                let _ = envelope.reply_tx.send(reply);
            }
            ControlCommand::OpenLiveInBrowser { url } => {
                let reply = self.run_live_panel_action(&url, None, PanelTarget::Browser);
                let _ = envelope.reply_tx.send(reply);
            }
            ControlCommand::CloseLivePanel => {
                self.close_live_panel();
                let _ = envelope
                    .reply_tx
                    .send(ControlResponse::ok(self.build_status_json()));
            }
            ControlCommand::SetLivePanelWidth { width } => {
                let response = if width.is_finite() {
                    self.resize_live_panel(width, true);
                    ControlResponse::ok(self.build_status_json())
                } else {
                    ControlResponse::err("width precisa ser um número finito")
                };
                let _ = envelope.reply_tx.send(response);
            }
            ControlCommand::RefreshCatalog => {
                self.spawn_catalog_refresh();
                let _ = envelope
                    .reply_tx
                    .send(ControlResponse::ok(self.build_status_json()));
            }
            ControlCommand::AddAccountFromCatalog {
                game_id,
                account_name,
                submit,
            } => {
                if self.ivars().overlay.get() != MainOverlay::Catalog {
                    self.open_catalog_panel();
                }
                let index = {
                    let guard = self.ivars().context.borrow();
                    guard
                        .as_ref()
                        .and_then(|ctx| ctx.hub.catalog_snapshot().ok().flatten())
                        .and_then(|snap| snap.catalog.games.iter().position(|g| g.id == game_id))
                };
                let Some(prefill) = index.and_then(|idx| self.add_account_from_catalog(idx)) else {
                    let _ = envelope.reply_tx.send(ControlResponse::err(format!(
                        "jogo '{game_id}' não está no catálogo exibido"
                    )));
                    return;
                };
                if !submit {
                    let _ = envelope
                        .reply_tx
                        .send(ControlResponse::ok(self.build_status_json()));
                    return;
                }
                if let Some(controls) = self.ivars().new_tab_controls.get() {
                    controls
                        .account_name_field
                        .setStringValue(&NSString::from_str(account_name.as_deref().unwrap_or("")));
                }
                match self.submit_current_new_tab_form() {
                    Ok((group, account)) => {
                        let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                            "prefill": { "url": prefill.url, "game_name": prefill.game_name },
                            "group": group,
                            "account": account,
                            "status": self.build_status_json(),
                        })));
                    }
                    Err(message) => {
                        let _ = envelope.reply_tx.send(ControlResponse::err(message));
                    }
                }
            }
            ControlCommand::VoteOnTopidle {
                game_id,
                in_browser,
            } => {
                if self.ivars().overlay.get() != MainOverlay::Catalog {
                    self.open_catalog_panel();
                }
                let index = {
                    let guard = self.ivars().context.borrow();
                    guard
                        .as_ref()
                        .and_then(|ctx| ctx.hub.catalog_snapshot().ok().flatten())
                        .and_then(|snap| snap.catalog.games.iter().position(|g| g.id == game_id))
                };
                let result = match index {
                    Some(idx) => self
                        .vote_on_topidle_from_catalog(idx, PanelTarget::from_in_browser(in_browser))
                        .map_err(|err| format!("jogo '{game_id}': {err}")),
                    None => Err(format!("jogo '{game_id}' não está no catálogo exibido")),
                };
                let _ = envelope.reply_tx.send(opened_link_response(result));
            }
            ControlCommand::OpenTopidleRanking { in_browser } => {
                let result = self.open_topidle_ranking(PanelTarget::from_in_browser(in_browser));
                let _ = envelope.reply_tx.send(opened_link_response(result));
            }
            ControlCommand::OpenWebPanelInBrowser => {
                self.open_panel_page_in_browser();
                let status = self
                    .ivars()
                    .live_panel_controls
                    .get()
                    .map(|controls| controls.status_label.stringValue().to_string());
                let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                    "live_status": status,
                    "status": self.build_status_json(),
                })));
            }
            ControlCommand::WebPanelCookieForTesting { name, value } => {
                self.web_panel_cookie_for_testing(name, value, envelope.reply_tx);
            }
            ControlCommand::RetrySession { account_id } => {
                let Ok(uuid) = Uuid::parse_str(&account_id) else {
                    let _ = envelope
                        .reply_tx
                        .send(ControlResponse::err("account_id UUID inválido"));
                    return;
                };
                match self.trigger_manual_retry(uuid) {
                    Ok(()) => {
                        let _ = envelope
                            .reply_tx
                            .send(ControlResponse::ok(self.build_status_json()));
                    }
                    Err(err) => {
                        let _ = envelope.reply_tx.send(ControlResponse::err(err));
                    }
                }
            }
            ControlCommand::TriggerWake => {
                let ws = NSWorkspace::sharedWorkspace();
                let ws_center = ws.notificationCenter();
                unsafe {
                    ws_center
                        .postNotificationName_object(NSWorkspaceDidWakeNotification, Some(&*ws));
                }
                let _ = envelope
                    .reply_tx
                    .send(ControlResponse::ok(self.build_status_json()));
            }
            ControlCommand::TerminateWebContent { account_id } => {
                let Ok(uuid) = Uuid::parse_str(&account_id) else {
                    let _ = envelope
                        .reply_tx
                        .send(ControlResponse::err("account_id UUID inválido"));
                    return;
                };
                let lookup = self
                    .ivars()
                    .webviews
                    .borrow()
                    .get(&uuid)
                    .map(|entry| webkit_process(&entry.webview, WebKitProcess::WebContent));
                let Some(crate::memory::ProcessLookup::Pid(web_pid)) = lookup else {
                    let _ = envelope.reply_tx.send(ControlResponse::err(
                        "processo WebContent indisponível para esta conta",
                    ));
                    return;
                };
                let rc = unsafe { kill(web_pid, SIGKILL_NUM) };
                if rc != 0 {
                    let _ = envelope.reply_tx.send(ControlResponse::err(format!(
                        "falha ao encerrar WebContent PID {web_pid} (rc={rc})"
                    )));
                    return;
                }
                let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                    "terminated_pid": web_pid,
                    "status": self.build_status_json(),
                })));
            }
            ControlCommand::GetHistory { account_id, limit } => {
                let parsed_acc = match account_id {
                    Some(raw) => match Uuid::parse_str(&raw) {
                        Ok(id) => Some(id),
                        Err(err) => {
                            let _ = envelope
                                .reply_tx
                                .send(ControlResponse::err(format!("account_id inválido: {err}")));
                            return;
                        }
                    },
                    None => None,
                };
                let events = {
                    let guard = self.ivars().context.borrow();
                    match guard.as_ref() {
                        Some(ctx) => ctx
                            .hub
                            .list_session_events(parsed_acc, limit.unwrap_or(100))
                            .unwrap_or_default(),
                        None => Vec::new(),
                    }
                };
                let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                    "events": events,
                    "notification_status": self.ivars().notifier.borrow().as_ref().map(|n| n.status()),
                })));
            }
            ControlCommand::SubmitNewTab {
                url,
                game_name,
                account_name,
            } => {
                if self.ivars().overlay.get() != MainOverlay::NewTab {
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
            ControlCommand::SelectGroup { group_id } => {
                let Ok(uuid) = Uuid::parse_str(&group_id) else {
                    let _ = envelope
                        .reply_tx
                        .send(ControlResponse::err("group_id UUID inválido"));
                    return;
                };
                match self.select_group(uuid) {
                    Ok(account) => {
                        let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                            "focused_account": account,
                            "status": self.build_status_json()
                        })));
                    }
                    Err(err) => {
                        let _ = envelope.reply_tx.send(ControlResponse::err(err));
                    }
                }
            }
            ControlCommand::SetSidebarMode { mode } => match SidebarMode::parse(&mode) {
                Ok(parsed) => match self.update_sidebar_state(|state| state.with_mode(parsed)) {
                    Ok(state) => {
                        let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                            "sidebar_mode": state.mode.as_str(),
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
            ControlCommand::ClickControl { control } => match self.click_chrome_control(&control) {
                Ok(()) => {
                    let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                        "status": self.build_status_json()
                    })));
                }
                Err(err) => {
                    let _ = envelope.reply_tx.send(ControlResponse::err(err));
                }
            },
            ControlCommand::PostKey { key, modifiers } => match self.post_key(&key, &modifiers) {
                Ok(()) => {
                    let _ = envelope
                        .reply_tx
                        .send(ControlResponse::ok(json!({ "queued": true })));
                }
                Err(err) => {
                    let _ = envelope.reply_tx.send(ControlResponse::err(err));
                }
            },
            ControlCommand::FocusControl { control } => match self.focus_chrome_control(&control) {
                Ok(accepted) => {
                    let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                        "accepted": accepted,
                        "first_responder": self.describe_first_responder(),
                    })));
                }
                Err(err) => {
                    let _ = envelope.reply_tx.send(ControlResponse::err(err));
                }
            },
            ControlCommand::PointerClick {
                control,
                click_count,
            } => match self.post_pointer_click(&control, click_count) {
                Ok(target) => {
                    let _ = envelope.reply_tx.send(ControlResponse::ok(target));
                }
                Err(err) => {
                    let _ = envelope.reply_tx.send(ControlResponse::err(err));
                }
            },
            ControlCommand::ResizeWindow { width, height } => {
                if let Some(window) = self.ivars().window.get() {
                    window.setContentSize(NSSize::new(width, height));
                }
                let _ = envelope.reply_tx.send(ControlResponse::ok(json!({
                    "status": self.build_status_json()
                })));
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
            ControlCommand::OpenLoginPanel { account_id } => {
                let result = parse_account_id(&account_id)
                    .and_then(|account_id| self.open_login_panel(account_id));
                let _ = envelope.reply_tx.send(match result {
                    Ok(()) => ControlResponse::ok(self.build_status_json()),
                    Err(message) => ControlResponse::err(message),
                });
            }
            ControlCommand::CloseLoginPanel => {
                self.close_login_panel();
                let _ = envelope
                    .reply_tx
                    .send(ControlResponse::ok(self.build_status_json()));
            }
            ControlCommand::SaveGameLogin { account_id, login } => {
                // Mesmo caminho do formulário: abre o cofre, preenche e envia.
                let result = parse_account_id(&account_id)
                    .and_then(|account_id| self.open_login_panel(account_id))
                    .and_then(|()| {
                        if let Some(controls) = self.ivars().login_controls.get() {
                            controls
                                .username_field
                                .setStringValue(&NSString::from_str(&login.username));
                            controls
                                .password_field
                                .setStringValue(&NSString::from_str(&login.password));
                            controls
                                .note_field
                                .setStringValue(&NSString::from_str(&login.note));
                        }
                        self.save_login_from_panel()
                    });
                let _ = envelope.reply_tx.send(match result {
                    Ok(()) => ControlResponse::ok(self.build_status_json()),
                    Err(message) => ControlResponse::err(message),
                });
            }
            ControlCommand::DeleteGameLogin { account_id } => {
                let result = parse_account_id(&account_id)
                    .and_then(|account_id| self.open_login_panel(account_id))
                    .and_then(|()| self.delete_login_from_panel());
                let _ = envelope.reply_tx.send(match result {
                    Ok(()) => ControlResponse::ok(self.build_status_json()),
                    Err(message) => ControlResponse::err(message),
                });
            }
            ControlCommand::RequestGameLoginSecret { account_id, action } => {
                let result = LoginSecretAction::parse(&action).and_then(|action| {
                    let account_id = parse_account_id(&account_id)?;
                    if self.ivars().overlay.get() != MainOverlay::Login
                        || self.ivars().login_account_id.get() != Some(account_id)
                    {
                        self.open_login_panel(account_id)?;
                    }
                    self.request_login_secret(action)
                });
                let _ = envelope.reply_tx.send(match result {
                    Ok(()) => ControlResponse::ok(self.build_status_json()),
                    Err(message) => ControlResponse::err(message),
                });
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
                let webview = if account_id == "panel" {
                    self.ivars()
                        .panel_session
                        .borrow()
                        .as_ref()
                        .map(|session| session.webview.clone())
                } else {
                    let Ok(uuid) = Uuid::parse_str(&account_id) else {
                        let _ = envelope
                            .reply_tx
                            .send(ControlResponse::err("account_id UUID inválido"));
                        return;
                    };
                    self.ivars()
                        .webviews
                        .borrow()
                        .get(&uuid)
                        .map(|entry| entry.webview.clone())
                };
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
            ControlCommand::StartDeviceLink {
                hub_url,
                device_name,
            } => {
                if let Some(controls) = self.ivars().activation_controls.get() {
                    if let Some(ref url) = hub_url {
                        controls
                            .hub_url_field
                            .setStringValue(&NSString::from_str(url));
                    }
                    if let Some(ref name) = device_name {
                        controls
                            .device_name_field
                            .setStringValue(&NSString::from_str(name));
                    }
                }
                self.start_device_link_flow(hub_url, device_name, Some(envelope.reply_tx));
            }
            ControlCommand::CancelDeviceLink => {
                self.cancel_device_link_flow();
                let _ = envelope
                    .reply_tx
                    .send(ControlResponse::ok(self.build_status_json()));
            }
            ControlCommand::VerifyDeviceLink => {
                self.spawn_verify_device_link(Some(envelope.reply_tx));
            }
            ControlCommand::UnlinkDevice => {
                self.spawn_unlink_device(Some(envelope.reply_tx));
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
        let (config, groups, selected_id, recent_events) = {
            let guard = self.ivars().context.borrow();
            match guard.as_ref() {
                Some(ctx) => (
                    Some(ctx.config.clone()),
                    ctx.hub.sidebar_groups().unwrap_or_default(),
                    ctx.hub.selected_account_id(),
                    ctx.hub.list_session_events(None, 50).unwrap_or_default(),
                ),
                None => (None, Vec::new(), None, Vec::new()),
            }
        };

        let webviews = self.ivars().webviews.borrow();
        let recovery = self.ivars().recovery.borrow();
        let groups_json: Vec<Value> = groups
            .iter()
            .map(|g| serialize_group_view(g, &webviews, &recovery))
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
                        let mut entry = tile.status_json();
                        let fields = entry.as_object_mut()?;
                        fields.insert("slot_index".into(), json!(idx));
                        fields.insert("account_id".into(), json!(acc_id.to_string()));
                        fields.insert("selected".into(), json!(selected_id == Some(*acc_id)));
                        fields.insert(
                            "sync_role".into(),
                            json!(self
                                .ivars()
                                .input_sync
                                .borrow()
                                .role_for(*acc_id)
                                .as_js_str()),
                        );
                        fields.insert("hidden".into(), json!(tile.container.isHidden()));
                        fields.insert("tile_frame".into(), ns_rect_to_json(tile_frame));
                        fields.insert("webview_frame".into(), json!(wv_frame.map(ns_rect_to_json)));
                        Some(entry)
                    })
                    .collect()
            })
            .unwrap_or_default();

        let notification_status = self.ivars().notifier.borrow().as_ref().map(|n| n.status());
        let activation_snapshot = self.ivars().activation.borrow().snapshot();
        let live_panel_json = {
            let session = self.ivars().panel_session.borrow();
            let web_pid: Option<i32> = session.as_ref().map(|session| {
                match webkit_process(&session.webview, WebKitProcess::WebContent) {
                    crate::memory::ProcessLookup::Pid(pid) => pid,
                    _ => 0,
                }
            });
            let channel = session.as_ref().and_then(|s| match &s.page {
                PanelPage::LivePage(channel) | PanelPage::LivePlayer(channel) => {
                    Some(channel.label())
                }
                PanelPage::TopIdle { .. } => None,
            });
            let current_url = session.as_ref().and_then(|s| {
                unsafe { s.webview.URL() }
                    .and_then(|url| url.absoluteString())
                    .map(|url| url.to_string())
            });
            json!({
                "open": self.ivars().showing_live_panel.get(),
                "webview_loaded": session.is_some(),
                "page_kind": session.as_ref().map(|s| s.page.kind()),
                "title": self
                    .ivars()
                    .live_panel_controls
                    .get()
                    .map(|controls| controls.title_label.stringValue().to_string()),
                "channel": channel,
                "panel_url": session.as_ref().map(|s| s.page.load_url()),
                "current_url": current_url,
                "loading": session.as_ref().map(|s| unsafe { s.webview.isLoading() }),
                "popup_open": session.as_ref().map(|s| s.popup.is_some()),
                "playback_failed": session.as_ref().map(|s| s.load_failed),
                "status_text": self
                    .ivars()
                    .live_panel_controls
                    .get()
                    .map(|controls| controls.status_label.stringValue().to_string()),
                "data_store_uuid": self.web_panel_data_store_uuid().map(|uuid| uuid.to_string()),
                "web_pid": web_pid,
                "key_view_chain": self.describe_live_panel_key_view_chain(),
                "size": self.live_panel_width_json(),
            })
        };

        let mut status = json!({
            "pid": std::process::id(),
            "app_version": env!("CARGO_PKG_VERSION"),
            "git_sha": crate::config::compile_time_git_sha(),
            "db_path": config.as_ref().map(|c| c.db_path.display().to_string()),
            "hub_url": config.as_ref().map(|c| c.hub_url.clone()),
            "activation": activation_snapshot,
            "skip_activation_for_testing": self.ivars().skip_activation.get(),
            "scheduling_policy": config.as_ref().map(|c| c.scheduling_policy.as_str()),
            "prevent_app_nap": config.as_ref().map(|c| c.prevent_app_nap).unwrap_or(false),
            "reconnect_backoff_ms": recovery.config().backoff_schedule_ms,
            "activity_assertion_active": self.ivars().activity_token.borrow().is_some(),
            "workspace_wake_observer_installed": self.ivars().workspace_wake_observer_installed.get(),
            "wake_reevaluations_count": recovery.wake_reevaluations_count(),
            "last_wake_at": recovery.last_wake_at(),
            "attention_count": recovery.attention_count(),
            "reconnecting_count": recovery.reconnecting_count(),
            "cancelled_retries_count": recovery.cancelled_retries_count(),
            "showing_history": self.ivars().overlay.get() == MainOverlay::History,
            "showing_catalog": self.ivars().overlay.get() == MainOverlay::Catalog,
            "catalog": self.catalog_status_json(),
            "login_vault": self.login_vault_status_json(&groups),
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
            "notification_status": notification_status,
            "recent_events": recent_events,
            "sidebar_groups": groups_json,
        });
        // Identificador da janela no servidor de janelas (capturas com `screencapture -l`).
        status["window_number"] = json!(self.ivars().window.get().map(|w| w.windowNumber()));
        // Se alguma parte da janela aparece na tela; coberta, o WebKit reporta `hidden`.
        status["window_on_screen"] = json!(self.ivars().window.get().map(|w| w
            .occlusionState()
            .contains(objc2_app_kit::NSWindowOcclusionState::Visible)));
        status["window_occlusion_ignored_for_testing"] = json!(self.no_activate_for_testing());
        // Área dos jogos (coordenadas dos quadros da Grade e das WebViews).
        status["grid_area"] = json!(self
            .ivars()
            .game_container
            .get()
            .map(|view| ns_rect_to_json(view.bounds())));
        // Fora do `json!` acima: o objeto já está no limite de recursão da macro.
        status["live_panel"] = live_panel_json;
        status["captured_browser_urls"] = json!(*self.ivars().captured_browser_urls.borrow());
        status["sidebar"] = self.sidebar_status_json();
        status["memory"] = self.memory_status_json();
        status["showing_settings"] = json!(self.ivars().overlay.get() == MainOverlay::Settings);
        status["settings"] = json!(self.current_app_settings());
        status["popout_account_ids"] = json!(self
            .popout_account_ids()
            .into_iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>());
        status["update_available_version"] = json!(self.visible_update_info().map(|u| u.version));
        status["input_sync"] = self.input_sync_status_json();
        status
    }

    // -----------------------------------------------------------------------
    // Núcleo Multi-Conta 2.0 (Fase 1): Settings, Zoom, Mute, Heartbeat, Grupo, Logout, Updater

    pub(super) fn current_app_settings(&self) -> AppSettings {
        self.ivars()
            .context
            .borrow()
            .as_ref()
            .map(|ctx| ctx.hub.settings().clone())
            .unwrap_or_default()
    }

    pub(super) fn mutate_settings(&self, f: impl FnOnce(&mut AppSettings)) -> AppSettings {
        let updated = {
            let mut guard = self.ivars().context.borrow_mut();
            let Some(ctx) = guard.as_mut() else {
                return AppSettings::default();
            };
            let mut next = ctx.hub.settings().clone();
            f(&mut next);
            ctx.hub.update_settings(next).unwrap_or_default()
        };

        self.ivars().recovery.borrow_mut().update_policy(
            updated.auto_reopen_enabled,
            updated.freeze_timeout_secs,
            updated.disconnect_reopen_secs,
        );
        if let Some(notifier) = self.ivars().notifier.borrow_mut().as_mut() {
            notifier.set_audio_policy(
                updated.alerts_enabled,
                updated.alert_sound_enabled,
                updated.audio_mute_mode,
            );
        }
        updated
    }

    /// Conta alvo para atalhos de zoom/mute: se uma janela pop-out está em foco (keyWindow),
    /// aplica nela; caso contrário, aplica na conta selecionada da janela principal.
    fn active_target_account_id(&self) -> Option<Uuid> {
        let mtm = MainThreadMarker::from(self);
        if let Some(key_win) = NSApplication::sharedApplication(mtm).keyWindow() {
            let key_ptr: *const NSWindow = &*key_win;
            for (acc_id, entry) in self.ivars().popout_windows.borrow().iter() {
                if std::ptr::eq(&*entry.window as *const NSWindow, key_ptr) {
                    return Some(*acc_id);
                }
            }
        }
        self.current_selected_account_id()
    }

    fn group_key_for_account(&self, account_id: Uuid) -> Option<String> {
        let guard = self.ivars().context.borrow();
        let ctx = guard.as_ref()?;
        let acc = ctx.hub.find_account(account_id).ok()??;
        let grp = ctx.hub.find_group(acc.group_id).ok()??;
        Some(grp.group_key)
    }

    fn apply_audio_settings_to_all_webviews(&self) {
        let (settings, accounts) = {
            let guard = self.ivars().context.borrow();
            match guard.as_ref() {
                Some(ctx) => (
                    ctx.hub.settings().clone(),
                    ctx.hub.active_accounts().unwrap_or_default(),
                ),
                None => return,
            }
        };
        let muted_by_id: HashMap<Uuid, bool> =
            accounts.into_iter().map(|a| (a.id, a.is_muted)).collect();
        for (acc_id, entry) in self.ivars().webviews.borrow().iter() {
            let acc_muted = muted_by_id.get(acc_id).copied().unwrap_or(false);
            apply_webview_mute(
                &entry.webview,
                settings.is_account_effectively_muted(acc_muted),
            );
        }
    }

    fn toggle_account_mute(&self, account_id: Uuid) -> Result<bool, String> {
        let (new_muted, effective_muted) = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard
                .as_mut()
                .ok_or_else(|| "RuntimeContext indisponível".to_string())?;
            let current = ctx
                .hub
                .find_account(account_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "conta não encontrada".to_string())?;
            let updated = ctx
                .hub
                .set_account_muted(account_id, !current.is_muted)
                .map_err(|e| e.to_string())?;
            let eff = ctx
                .hub
                .settings()
                .is_account_effectively_muted(updated.is_muted);
            (updated.is_muted, eff)
        };

        if let Some(entry) = self.ivars().webviews.borrow().get(&account_id) {
            apply_webview_mute(&entry.webview, effective_muted);
        }
        self.sync_popout_window_header(account_id);
        self.rebuild_sidebar();
        self.relayout_views();
        if self.ivars().overlay.get() == MainOverlay::Settings {
            self.rebuild_settings_panel();
        }
        Ok(new_muted)
    }

    fn adjust_account_zoom(&self, account_id: Uuid, delta: i16) -> Result<u16, String> {
        let current_zoom = {
            let guard = self.ivars().context.borrow();
            let ctx = guard
                .as_ref()
                .ok_or_else(|| "RuntimeContext indisponível".to_string())?;
            ctx.hub
                .find_account(account_id)
                .map_err(|e| e.to_string())?
                .map(|a| a.zoom_percent)
                .unwrap_or(DEFAULT_ZOOM_PERCENT)
        };
        let next = step_zoom_percent(current_zoom, delta);
        self.set_account_zoom_exact(account_id, next)
    }

    fn set_account_zoom_exact(&self, account_id: Uuid, zoom_percent: u16) -> Result<u16, String> {
        let updated = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard
                .as_mut()
                .ok_or_else(|| "RuntimeContext indisponível".to_string())?;
            ctx.hub
                .set_account_zoom(account_id, zoom_percent)
                .map_err(|e| e.to_string())?
        };
        if let Some(entry) = self.ivars().webviews.borrow().get(&account_id) {
            unsafe {
                entry.webview.setPageZoom(zoom_factor(updated.zoom_percent));
            }
        }
        self.sync_popout_window_header(account_id);
        self.rebuild_sidebar();
        if self.ivars().overlay.get() == MainOverlay::Settings {
            self.rebuild_settings_panel();
        }
        Ok(updated.zoom_percent)
    }

    /// "Atualizar todas": no grupo atual, ativa contas fechadas (até o limite de 4),
    /// iguala o zoom pela 1ª conta do grupo, recarrega todas e dispara o hook para módulos de jogo.
    fn refresh_current_group(&self) -> Result<usize, String> {
        if !self.activation_allows_games() {
            return Err("ative o vínculo do Mac antes de atualizar contas".to_string());
        }
        let mtm = MainThreadMarker::from(self);
        let (group_key, group_name, accounts, policy) = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard
                .as_mut()
                .ok_or_else(|| "RuntimeContext indisponível".to_string())?;
            let group_id = ctx
                .hub
                .current_group_id()
                .or_else(|| {
                    ctx.hub
                        .selected_account_id()
                        .and_then(|id| ctx.hub.find_account(id).ok().flatten())
                        .map(|a| a.group_id)
                })
                .ok_or_else(|| "nenhum grupo de jogo selecionado".to_string())?;
            let group = ctx
                .hub
                .find_group(group_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "grupo de jogo não encontrado".to_string())?;
            let mut active = ctx
                .hub
                .activate_group_accounts_up_to_limit(group_id)
                .map_err(|e| e.to_string())?;
            // Iguala o zoom pela 1ª conta do grupo.
            if let Some(first_zoom) = active.first().map(|a| a.zoom_percent) {
                for acc in &mut active {
                    if acc.zoom_percent != first_zoom {
                        if let Ok(updated) = ctx.hub.set_account_zoom(acc.id, first_zoom) {
                            *acc = updated;
                        }
                    }
                }
            }
            (
                group.group_key,
                group.name,
                active,
                ctx.config.scheduling_policy,
            )
        };

        for acc in &accounts {
            let existed = self.ivars().webviews.borrow().contains_key(&acc.id);
            if !existed {
                self.create_webview_for_account(mtm, acc, &group_name, policy);
            } else {
                if let Some(entry) = self.ivars().webviews.borrow().get(&acc.id) {
                    unsafe {
                        entry.webview.setPageZoom(zoom_factor(acc.zoom_percent));
                    }
                }
                self.reload_webview_in_place(acc.id);
            }
            self.sync_popout_window_header(acc.id);
        }

        self.notify_group_refreshed(&group_key);

        self.sync_activity_assertion();
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.relayout_views();
        self.rebuild_status_menu();
        self.update_window_title();
        Ok(accounts.len())
    }

    /// Hook extensível chamado ao concluir "Atualizar todas" em um grupo de jogo.
    pub(super) fn notify_group_refreshed(&self, group_key: &str) {
        eprintln!("[idle-hub] grupo atualizado: {group_key}");
        if module_for_group_key(group_key) == Some(GameModuleId::PokeAfk) {
            self.trigger_pokeafk_passive_inspect_now();
            if self.is_pokeafk_hub_open() {
                self.push_pokeafk_ui_state();
            }
        }
    }

    /// "Sair da conta": limpa cookies, localStorage, IndexedDB e cache do `WKWebsiteDataStore`
    /// da conta e recarrega a URL do jogo, preservando o `AccountProfile`, zoom, mute e histórico.
    fn clear_account_login_data(&self, account_id: Uuid) -> Result<(), String> {
        let mtm = MainThreadMarker::from(self);
        let account = {
            let mut guard = self.ivars().context.borrow_mut();
            let ctx = guard
                .as_mut()
                .ok_or_else(|| "RuntimeContext indisponível".to_string())?;
            ctx.hub
                .clear_account_session_metadata(account_id)
                .map_err(|e| e.to_string())?
        };

        let data_store = self
            .ivars()
            .webviews
            .borrow()
            .get(&account_id)
            .map(|entry| entry.data_store.clone())
            .unwrap_or_else(|| {
                let ns_uuid = nsuuid_from_uuid(account.data_store_uuid);
                unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&ns_uuid, mtm) }
            });

        let all_types = unsafe { WKWebsiteDataStore::allWebsiteDataTypes(mtm) };
        let epoch = NSDate::dateWithTimeIntervalSince1970(0.0);
        let reload_url = account.url.clone();
        let completion = RcBlock::new(move || {
            ACTIVE_DELEGATE.with(|slot| {
                if let Some(delegate) = slot.borrow().as_ref() {
                    if delegate.ivars().is_terminating.get() {
                        return;
                    }
                    if let Some(entry) = delegate.ivars().webviews.borrow().get(&account_id) {
                        let ns_url_str = NSString::from_str(&reload_url);
                        if let Some(ns_url) = NSURL::URLWithString(&ns_url_str) {
                            let req = NSURLRequest::requestWithURL(&ns_url);
                            let _ = unsafe { entry.webview.loadRequest(&req) };
                        }
                    }
                    if let Some(ctrl) = delegate.ivars().settings_controls.get() {
                        *ctrl.feedback_text.borrow_mut() = Some((
                            format!(
                                "Dados de login da conta “{}” limpos. Perfil e histórico preservados.",
                                account.account_name
                            ),
                            false,
                        ));
                    }
                    if delegate.ivars().overlay.get() == MainOverlay::Settings {
                        delegate.rebuild_settings_panel();
                    }
                }
            });
        });

        unsafe {
            data_store.removeDataOfTypes_modifiedSince_completionHandler(
                &all_types,
                &epoch,
                &completion,
            );
        }

        // O login do TopIdle desta conta fica em um perfil à parte e sai junto.
        if self.panel_topidle_account() == Some(account_id) {
            self.close_live_panel();
        }
        let topidle_uuid = nsuuid_from_uuid(crate::topidle::topidle_data_store_uuid_for_account(
            account_id,
        ));
        let done = RcBlock::new(|| {});
        unsafe {
            WKWebsiteDataStore::dataStoreForIdentifier(&topidle_uuid, mtm)
                .removeDataOfTypes_modifiedSince_completionHandler(&all_types, &epoch, &done);
        }
        Ok(())
    }

    // --- Heartbeat (15s) para FreezeDetected (45s) e ProlongedDisconnect (120s) ---

    fn start_heartbeat_timer(&self) {
        self.stop_heartbeat_timer();
        let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            ACTIVE_DELEGATE.with(|slot| {
                if let Some(delegate) = slot.borrow().as_ref() {
                    delegate.run_heartbeat_tick();
                }
            });
        });
        let timer =
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(15.0, true, &block) };
        *self.ivars().heartbeat_timer.borrow_mut() = Some(timer);
    }

    fn stop_heartbeat_timer(&self) {
        if let Some(timer) = self.ivars().heartbeat_timer.borrow_mut().take() {
            timer.invalidate();
        }
    }

    fn run_heartbeat_tick(&self) {
        if self.ivars().is_terminating.get() {
            return;
        }
        let mtm = MainThreadMarker::from(self);
        let now = unix_now();

        let actions = {
            let hb_map = self.ivars().last_heartbeat_ok_at.borrow();
            self.ivars()
                .recovery
                .borrow_mut()
                .check_heartbeat_and_disconnect_timeouts(now, &hb_map)
        };
        self.execute_recovery_actions(actions);
        self.maybe_auto_optimize_heavy_tabs(now);
        self.check_vote_reminders(now);
        self.refresh_live_status(false);
        self.refresh_local_build_update();
        self.push_hunt_monitor();

        let world = unsafe { WKContentWorld::defaultClientWorld(mtm) };
        let script = ns_string!("\"ok\"");
        let targets: Vec<(Uuid, Retained<WKWebView>)> = self
            .ivars()
            .webviews
            .borrow()
            .iter()
            .map(|(id, entry)| (*id, entry.webview.clone()))
            .collect();

        for (account_id, webview) in targets {
            let handler = RcBlock::new(move |_res: *mut AnyObject, error: *mut NSError| {
                if error.is_null() {
                    ACTIVE_DELEGATE.with(|slot| {
                        if let Some(delegate) = slot.borrow().as_ref() {
                            if delegate.ivars().is_terminating.get() {
                                return;
                            }
                            let ts = unix_now();
                            delegate
                                .ivars()
                                .last_heartbeat_ok_at
                                .borrow_mut()
                                .insert(account_id, ts);
                            delegate
                                .ivars()
                                .recovery
                                .borrow_mut()
                                .on_heartbeat_ok(account_id, ts);
                        }
                    });
                }
            });
            unsafe {
                webview.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                    script,
                    None,
                    &world,
                    Some(&handler),
                );
            }
        }
    }

    /// Atualiza a pill de voto e avisa as contas ativas cuja espera terminou desde a última checagem.
    fn check_vote_reminders(&self, now: i64) {
        let since = self.ivars().last_vote_check_at.replace(now);
        if !self.current_app_settings().vote_reminder_enabled {
            return;
        }
        let ready: Vec<_> = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            ctx.hub
                .storage()
                .list_accounts()
                .unwrap_or_default()
                .into_iter()
                .filter(|a| {
                    a.is_active && crate::topidle::vote_became_ready(a.last_voted_at, since, now)
                })
                .filter_map(|a| {
                    let group = ctx.hub.storage().find_group(a.group_id).ok()??;
                    Some((group, a))
                })
                .collect()
        };
        for (group, account) in &ready {
            if self
                .topidle_vote_link_for_group_key(&group.group_key, Some(&group.name))
                .is_none()
            {
                continue;
            }
            let request = NotificationRequest {
                account_id: Some(account.id),
                game_name: group.name.clone(),
                account_name: account.account_name.clone(),
                data_store_uuid: Some(account.data_store_uuid),
                kind: NotificationKind::VoteAvailable,
                sound_kind: NotificationKind::VoteAvailable.default_sound(),
                title: format!("Voto disponível: {}", group.name),
                subtitle: format!("TopIdle · {}", account.account_name),
                body: format!(
                    "“{}” já pode votar de novo. Clique para focar a conta.",
                    account.account_name
                ),
                created_at: now,
            };
            if let Some(notifier) = self.ivars().notifier.borrow_mut().as_mut() {
                let _ = notifier.dispatch(&request);
            }
        }
        if !ready.is_empty() {
            self.rebuild_sidebar();
        }
        self.sync_vote_pill();
    }

    /// Recria a `WKWebView` da conta de forma limpa no mesmo `data_store_uuid`
    /// (usada na recuperação de desconexão prolongada).
    fn reopen_webview_cleanly(&self, account_id: Uuid) {
        let mtm = MainThreadMarker::from(self);
        let was_popped_out = self.is_account_popped_out(account_id);
        let info = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            let Ok(Some(account)) = ctx.hub.find_account(account_id) else {
                return;
            };
            let game_name = ctx
                .hub
                .group_name_for_account(account_id)
                .unwrap_or_else(|_| "Jogo".to_string());
            (account, game_name, ctx.config.scheduling_policy)
        };
        self.destroy_webview(account_id);
        self.create_webview_for_account(mtm, &info.0, &info.1, info.2);
        if was_popped_out {
            let _ = self.pop_out_account(account_id);
        }
        self.relayout_views();
    }

    // --- Atualizador Nativo Leve (GitHub Releases + SHA-256) ---

    pub(super) fn visible_update_info(&self) -> Option<UpdateInfo> {
        let info = self.ivars().update_state.borrow().available.clone()?;
        let dismissed = self.current_app_settings().dismissed_update_version;
        if dismissed.as_deref() == Some(info.version.as_str()) {
            None
        } else {
            Some(info)
        }
    }

    fn refresh_local_build_update(&self) {
        let detected = detect_local_build_update();
        let changed = {
            let mut st = self.ivars().update_state.borrow_mut();
            if st.local_build != detected {
                st.local_build = detected;
                true
            } else {
                false
            }
        };
        if changed {
            self.sync_top_bar();
            if self.ivars().overlay.get() == MainOverlay::Settings {
                self.rebuild_settings_panel();
            }
            self.sync_update_sheet();
        }
    }

    fn install_local_build_now(&self) {
        let Some(local) = self.ivars().update_state.borrow().local_build.clone() else {
            self.refresh_local_build_update();
            return;
        };
        let mut should_relaunch = false;
        {
            let mut st = self.ivars().update_state.borrow_mut();
            match install_local_app_and_relaunch(&local.app_bundle_path) {
                Ok(Some(msg)) => {
                    st.last_error = None;
                    st.status_message = Some(msg);
                    should_relaunch = true;
                }
                Ok(None) => {
                    st.last_error = None;
                }
                Err(err) => {
                    st.last_error = Some(err);
                }
            }
        }
        self.sync_update_sheet();
        if self.ivars().overlay.get() == MainOverlay::Settings {
            self.rebuild_settings_panel();
        }
        if should_relaunch {
            self.quit_app_cleanly(false);
        }
    }

    fn spawn_update_check(&self, manual: bool) {
        self.refresh_local_build_update();
        {
            let mut st = self.ivars().update_state.borrow_mut();
            if st.checking {
                return;
            }
            st.checking = true;
            if manual {
                st.last_error = None;
                st.status_message = Some("Verificando atualizações…".to_string());
            }
        }
        if self.ivars().overlay.get() == MainOverlay::Settings {
            self.rebuild_settings_panel();
        }

        let tx = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            ctx.link_event_tx.clone()
        };

        thread::spawn(move || {
            let result = check_for_updates(CURRENT_APP_VERSION);
            let _ = tx.send(LinkUiEvent::UpdateChecked { result, manual });
            wake_main_thread();
        });
    }

    fn handle_update_check_result(&self, result: Result<UpdateCheckOutcome, String>, manual: bool) {
        self.mutate_settings(|s| s.last_update_check_at = Some(unix_now()));
        let mut open_sheet = false;
        {
            let mut st = self.ivars().update_state.borrow_mut();
            st.checking = false;
            match result {
                Ok(UpdateCheckOutcome::UpToDate { current_version }) => {
                    st.available = None;
                    st.last_error = None;
                    st.status_message = Some(format!(
                        "Você já está na versão mais recente (v{current_version})."
                    ));
                }
                Ok(UpdateCheckOutcome::UpdateAvailable(info)) => {
                    st.last_error = None;
                    st.status_message = Some(format!("Nova versão v{} disponível.", info.version));
                    st.available = Some(info.clone());
                    if manual {
                        open_sheet = true;
                    }
                }
                Err(err) => {
                    st.last_error = Some(err);
                    st.status_message = None;
                }
            }
        }
        self.sync_top_bar();
        if self.ivars().overlay.get() == MainOverlay::Settings {
            self.rebuild_settings_panel();
        }
        self.sync_update_sheet();
        if open_sheet {
            self.open_update_sheet();
        }
    }

    fn start_update_download(&self) {
        let Some(info) = self.ivars().update_state.borrow().available.clone() else {
            if self.ivars().update_state.borrow().local_build.is_some() {
                self.install_local_build_now();
            }
            return;
        };
        if info.dmg_asset.is_none() || info.sha256_asset.is_none() {
            let _ = self.open_url_in_default_browser(&info.html_url);
            return;
        }
        {
            let mut st = self.ivars().update_state.borrow_mut();
            if st.downloading {
                return;
            }
            st.downloading = true;
            st.downloaded_bytes = 0;
            st.total_bytes = info.dmg_asset.as_ref().map(|a| a.size);
            st.last_error = None;
            st.status_message = None;
        }
        self.sync_update_sheet();

        let tx = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            ctx.link_event_tx.clone()
        };

        thread::spawn(move || {
            let tx_prog = tx.clone();
            let result = download_and_verify_update(&info, move |downloaded, total| {
                let _ = tx_prog.send(LinkUiEvent::UpdateDownloadProgress { downloaded, total });
                wake_main_thread();
            });
            let _ = tx.send(LinkUiEvent::UpdateDownloadFinished { result });
            wake_main_thread();
        });
    }

    /// Otimiza RAM recarregando abas pesadas (acima do limite em `settings.ram_alert_threshold_mb`)
    /// ou todas as abas do escopo caso o usuário clique manualmente e nenhuma esteja acima do limite.
    pub(super) fn optimize_memory_tabs(
        &self,
        group_filter: Option<Uuid>,
        account_filter: Option<Uuid>,
    ) {
        let threshold_bytes =
            u64::from(self.current_app_settings().ram_alert_threshold_mb) * 1024 * 1024;
        let candidates: Vec<Uuid> = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            ctx.hub
                .sidebar_groups()
                .unwrap_or_default()
                .into_iter()
                .filter(|g| group_filter.is_none_or(|gid| g.group.id == gid))
                .flat_map(|g| g.accounts.into_iter())
                .filter(|acc| acc.is_active && account_filter.is_none_or(|aid| acc.id == aid))
                .map(|acc| acc.id)
                .collect()
        };
        if candidates.is_empty() {
            return;
        }
        let heavy: Vec<Uuid> = candidates
            .iter()
            .copied()
            .filter(|id| {
                self.tab_memory(*id)
                    .and_then(|m| m.bytes())
                    .is_some_and(|b| b >= threshold_bytes)
            })
            .collect();
        let targets = if account_filter.is_some() || heavy.is_empty() {
            candidates
        } else {
            heavy
        };

        let mut optimized = 0usize;
        for acc_id in targets {
            let wv = self
                .ivars()
                .webviews
                .borrow()
                .get(&acc_id)
                .map(|entry| entry.webview.clone());
            if let Some(webview) = wv {
                unsafe {
                    let _ = webview.reload();
                }
                let now = unix_now();
                self.ivars()
                    .last_heartbeat_ok_at
                    .borrow_mut()
                    .insert(acc_id, now);
                self.ivars()
                    .recovery
                    .borrow_mut()
                    .note_ram_reload(acc_id, now);
                optimized += 1;
            }
        }
        if optimized > 0 {
            self.mark_memory_dirty(None);
            if let Some(ctrl) = self.ivars().settings_controls.get() {
                *ctrl.feedback_text.borrow_mut() = Some((
                    format!(
                        "⚡ Otimização concluída: {optimized} aba(s) recarregada(s) para liberar RAM."
                    ),
                    false,
                ));
                if self.ivars().overlay.get() == MainOverlay::Settings {
                    self.rebuild_settings_panel();
                }
            }
            self.rebuild_status_menu();
        }
    }

    fn maybe_auto_optimize_heavy_tabs(&self, now: i64) {
        let settings = self.current_app_settings();
        if settings.auto_optimize_ram_hours == 0 {
            return;
        }
        let min_age_secs = i64::from(settings.auto_optimize_ram_hours) * 3_600;
        let threshold_bytes = u64::from(settings.ram_alert_threshold_mb) * 1024 * 1024;
        let ids: Vec<Uuid> = self.ivars().webviews.borrow().keys().copied().collect();
        for acc_id in ids {
            let age_ok = self
                .ivars()
                .recovery
                .borrow()
                .ram_reload_due(acc_id, now, min_age_secs);
            let heavy = self
                .tab_memory(acc_id)
                .and_then(|m| m.bytes())
                .is_some_and(|b| b >= threshold_bytes);
            if age_ok && heavy {
                self.optimize_memory_tabs(None, Some(acc_id));
                break;
            }
        }
    }

    /// Resolve link oficial de votação no TopIdle para um `group_key` a partir do catálogo
    /// salvo ou do mapeamento oficial verificado em [`crate::topidle`].
    pub(super) fn topidle_vote_link_for_group_key(
        &self,
        group_key: &str,
        group_name_hint: Option<&str>,
    ) -> Option<(String, String)> {
        let norm = group_key.trim().to_ascii_lowercase();
        let norm_trimmed = norm.strip_prefix("www.").unwrap_or(&norm);
        {
            let guard = self.ivars().context.borrow();
            if let Some(ctx) = guard.as_ref() {
                if let Ok(Some(snap)) = ctx.hub.catalog_snapshot() {
                    for game in &snap.catalog.games {
                        let game_host = crate::url_policy::validate_game_url(&game.url)
                            .ok()
                            .map(|v| v.group_key.to_ascii_lowercase())
                            .unwrap_or_default();
                        let game_host_trimmed =
                            game_host.strip_prefix("www.").unwrap_or(&game_host);
                        if game_host_trimmed == norm_trimmed {
                            if let Some(vote_url) = game.topidle_vote_url() {
                                return Some((vote_url, game.name.clone()));
                            }
                        }
                    }
                }
            }
        }
        if let Some((slug, display_name)) =
            crate::topidle::known_topidle_game_for_host(group_key, group_name_hint)
        {
            if let Ok(vote_url) = crate::topidle::topidle_vote_url(slug) {
                return Some((vote_url, display_name.to_string()));
            }
        }
        None
    }

    fn vote_for_group_or_account(&self, group_id: Uuid, account_id: Option<Uuid>) {
        let (group_name, group_key, resolved_account) = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            let Some(group) = ctx.hub.storage().find_group(group_id).ok().flatten() else {
                return;
            };
            let accounts = ctx.hub.accounts_in_group(group_id).unwrap_or_default();
            let selected_id = ctx.hub.selected_account_id();
            let resolved = account_id
                .and_then(|aid| accounts.iter().find(|a| a.id == aid).cloned())
                .or_else(|| {
                    selected_id.and_then(|sid| accounts.iter().find(|a| a.id == sid).cloned())
                })
                .or_else(|| accounts.iter().find(|a| a.is_active).cloned())
                .or_else(|| accounts.first().cloned());
            (group.name, group.group_key, resolved)
        };
        let resolved_id = resolved_account.as_ref().map(|a| a.id);
        let acc_suffix = resolved_account
            .as_ref()
            .map(|a| format!(" · {}", a.account_name))
            .unwrap_or_default();
        let target = self.panel_target_for_click();
        let vote_link = self.topidle_vote_link_for_group_key(&group_key, Some(&group_name));
        // Reabrir a página durante a espera não reinicia a contagem, e o ranking não é voto.
        let now = unix_now();
        let starts_cycle = vote_link.is_some()
            && resolved_account
                .as_ref()
                .is_some_and(|a| VoteStatus::at(a.last_voted_at, now) == VoteStatus::Ready);
        let opened = if let Some((vote_url, game_name)) = vote_link {
            self.open_topidle_link_for_account(
                &vote_url,
                Some(&format!("Votação de {game_name}{acc_suffix}")),
                target,
                resolved_id,
            )
        } else {
            self.open_topidle_link_for_account(
                TOPIDLE_RANKING_URL,
                Some(&format!("Ranking mensal{acc_suffix}")),
                target,
                resolved_id,
            )
        };
        if let Err(err) = opened {
            eprintln!("[idle-hub] votar no TopIdle ({group_key}): {err}");
            return;
        }
        if starts_cycle {
            if let (Some(aid), Some(ctx)) =
                (resolved_id, self.ivars().context.borrow_mut().as_mut())
            {
                let _ = ctx.hub.mark_account_voted(aid, now);
            }
            self.rebuild_sidebar();
            self.sync_vote_pill();
        }
    }

    fn select_group_and_refresh(&self, group_id: Uuid) {
        let _ = self.select_group(group_id);
        let _ = self.refresh_current_group();
    }

    fn toggle_mute_entire_group(&self, group_id: Uuid) {
        let new_muted = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            ctx.hub
                .accounts_in_group(group_id)
                .unwrap_or_default()
                .iter()
                .any(|a| !a.is_muted)
        };
        if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
            let _ = ctx.hub.set_group_muted(group_id, new_muted);
        }
        self.apply_audio_settings_to_all_webviews();
        self.sync_top_bar();
        self.sync_all_popout_headers();
        self.rebuild_sidebar();
    }

    fn move_group_in_sidebar(&self, group_id: Uuid, delta: i32) {
        let changed = {
            let mut guard = self.ivars().context.borrow_mut();
            guard
                .as_mut()
                .and_then(|ctx| ctx.hub.move_group_order(group_id, delta).ok())
                .unwrap_or(false)
        };
        if changed {
            self.rebuild_sidebar();
            self.rebuild_status_menu();
        }
    }

    fn move_account_in_sidebar(&self, account_id: Uuid, delta: i32) {
        let changed = {
            let mut guard = self.ivars().context.borrow_mut();
            guard
                .as_mut()
                .and_then(|ctx| ctx.hub.move_account_order(account_id, delta).ok())
                .unwrap_or(false)
        };
        if changed {
            self.rebuild_sidebar();
            self.relayout_views();
            self.rebuild_status_menu();
        }
    }

    fn handle_update_download_finished(&self, result: Result<std::path::PathBuf, String>) {
        let mut st = self.ivars().update_state.borrow_mut();
        st.downloading = false;
        let mut should_relaunch = false;
        match result {
            Ok(path) => match install_verified_dmg_and_relaunch(&path) {
                Ok(Some(msg)) => {
                    st.last_error = None;
                    st.status_message = Some(msg);
                    should_relaunch = true;
                }
                Ok(None) => {
                    st.last_error = None;
                    st.status_message = Some(format!(
                        "SHA-256 verificado! Instalador {} aberto no Finder.",
                        path.file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("IdleHub.dmg")
                    ));
                }
                Err(err) => {
                    let _ = open_verified_dmg(&path);
                    st.last_error = Some(err);
                }
            },
            Err(err) => {
                st.last_error = Some(err);
            }
        }
        drop(st);
        self.sync_update_sheet();
        if self.ivars().overlay.get() == MainOverlay::Settings {
            self.rebuild_settings_panel();
        }
        if should_relaunch {
            self.quit_app_cleanly(false);
        }
    }

    fn dismiss_available_update(&self) {
        if let Some(info) = self.ivars().update_state.borrow().available.clone() {
            self.mutate_settings(|s| s.dismissed_update_version = Some(info.version));
        }
        self.close_update_sheet();
        self.sync_top_bar();
        if self.ivars().overlay.get() == MainOverlay::Settings {
            self.rebuild_settings_panel();
        }
    }

    // -----------------------------------------------------------------------
    // Ponte WebKit reutilizável e Sincronização de Controles (Fase 2)

    /// Configura o `WKUserContentController` de uma `WKWebView` de jogo.
    ///
    /// Estrutura extensível: a Fase 2 registra `SYNC_BRIDGE_JS` + handler `idleHubSync` em todos
    /// os jogos; a Fase 3 adicionará aqui os scripts específicos de domínio (ex.: `pokeafk.io`) e
    /// o handler `idleHubPokeAfk` no mesmo `WKUserContentController`.
    fn configure_game_user_content_controller(
        &self,
        mtm: MainThreadMarker,
        _account: &AccountProfile,
        group_key: &str,
        handler: &GameScriptMessageHandler,
    ) -> (Retained<WKUserContentController>, Vec<&'static str>) {
        let ucc = unsafe { WKUserContentController::new(mtm) };
        let mut registered_handlers = Vec::new();

        let sync_script = unsafe {
            WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(mtm),
                &NSString::from_str(SYNC_BRIDGE_JS),
                WKUserScriptInjectionTime::AtDocumentStart,
                true,
            )
        };
        unsafe {
            ucc.addUserScript(&sync_script);
            ucc.addScriptMessageHandler_name(
                ProtocolObject::from_ref(handler),
                &NSString::from_str(SYNC_MESSAGE_HANDLER_NAME),
            );
        }
        registered_handlers.push(SYNC_MESSAGE_HANDLER_NAME);

        // Fase 3: ponte estritamente passiva injetada EXCLUSIVAMENTE em abas `pokeafk.io`.
        if module_for_group_key(group_key) == Some(GameModuleId::PokeAfk) {
            let observer_script = unsafe {
                WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                    WKUserScript::alloc(mtm),
                    &NSString::from_str(POKEAFK_OBSERVER_JS),
                    WKUserScriptInjectionTime::AtDocumentStart,
                    true,
                )
            };
            unsafe {
                ucc.addUserScript(&observer_script);
            }
            if self.ivars().pokeafk_state.borrow().diagnostic_enabled {
                let diag_script = unsafe {
                    WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                        WKUserScript::alloc(mtm),
                        &NSString::from_str(&build_set_diagnostic_js(true)),
                        WKUserScriptInjectionTime::AtDocumentStart,
                        true,
                    )
                };
                unsafe {
                    ucc.addUserScript(&diag_script);
                }
            }
            unsafe {
                ucc.addScriptMessageHandler_name(
                    ProtocolObject::from_ref(handler),
                    &NSString::from_str(POKEAFK_MESSAGE_HANDLER_NAME),
                );
            }
            registered_handlers.push(POKEAFK_MESSAGE_HANDLER_NAME);
        }

        (ucc, registered_handlers)
    }

    fn handle_game_script_message(&self, account_id: Uuid, handler_name: &str, raw_body: &str) {
        if self.ivars().is_terminating.get() {
            return;
        }
        match handler_name {
            SYNC_MESSAGE_HANDLER_NAME => self.handle_input_sync_message(account_id, raw_body),
            POKEAFK_MESSAGE_HANDLER_NAME => self.handle_pokeafk_game_message(account_id, raw_body),
            _ => {}
        }
    }

    fn handle_input_sync_message(&self, account_id: Uuid, raw_body: &str) {
        let Ok(msg) = parse_bridge_message(raw_body) else {
            return;
        };

        if let SyncBridgeMessage::Blocked { reason } = msg {
            let role = self.ivars().input_sync.borrow().role_for(account_id);
            if role != SyncRole::Off {
                self.ivars()
                    .input_sync
                    .borrow_mut()
                    .record_blocked_event(reason);
                if self.ivars().overlay.get() == MainOverlay::Settings {
                    self.rebuild_settings_panel();
                }
            }
            return;
        }

        if self.ivars().view_mode.get() != ViewMode::Grid
            || self.ivars().overlay.get() != MainOverlay::None
            || self.ivars().window_state.get() != WindowState::Visible
        {
            return;
        }

        let Some(raw_event) = msg.into_sync_event() else {
            return;
        };
        let Some(event) = validate_and_normalize_event(raw_event) else {
            return;
        };

        let (followers, blocked_terms) = {
            let mut sync = self.ivars().input_sync.borrow_mut();
            if sync.role_for(account_id) != SyncRole::Leader {
                return;
            }
            sync.record_synced_event();
            (sync.follower_ids.clone(), sync.safety_blocked_terms.clone())
        };

        let replay_js = build_replay_event_js(&event, &blocked_terms);
        let popouts = self.ivars().popout_windows.borrow();
        let webviews = self.ivars().webviews.borrow();
        for follower_id in followers {
            if popouts.contains_key(&follower_id) {
                continue;
            }
            if let Some(entry) = webviews.get(&follower_id) {
                evaluate_in_page_world(&entry.webview, &replay_js);
            }
        }
    }

    fn push_sync_role_to_webview(
        &self,
        account_id: Uuid,
        role: SyncRole,
        blocked_terms: &[String],
    ) {
        if let Some(entry) = self.ivars().webviews.borrow().get(&account_id) {
            evaluate_in_page_world(&entry.webview, &build_set_role_js(role, blocked_terms));
        }
    }

    fn toggle_input_sync_shortcut(&self) -> Result<(), String> {
        if self.ivars().input_sync.borrow().is_active() {
            self.deactivate_input_sync("Sincronização desativada pelo atalho ⌘⇧S.");
            return Ok(());
        }
        let Some(selected_id) = self.current_selected_account_id() else {
            let msg =
                "Selecione uma conta com ao menos 2 sessões abertas no grupo para sincronizar."
                    .to_string();
            *self.ivars().sidebar_notice.borrow_mut() = Some(msg.clone());
            self.rebuild_sidebar();
            return Err(msg);
        };
        self.activate_input_sync(selected_id)
    }

    fn toggle_input_sync_for_account(&self, account_id: Uuid) -> Result<(), String> {
        let is_current_leader = self.ivars().input_sync.borrow().leader_account_id
            == Some(account_id)
            && self.ivars().input_sync.borrow().is_active();
        if is_current_leader {
            self.deactivate_input_sync("Sincronização desativada pelo usuário.");
            return Ok(());
        }
        self.activate_input_sync(account_id)
    }

    fn activate_input_sync(&self, leader_id: Uuid) -> Result<(), String> {
        if !self.activation_allows_games() {
            return Err("ative o vínculo do Mac antes de sincronizar controles".to_string());
        }
        if self.is_account_popped_out(leader_id) {
            let msg =
                "Devolva a conta destacada à grade 2×2 antes de usá-la como Líder da sincronização."
                    .to_string();
            *self.ivars().sidebar_notice.borrow_mut() = Some(msg.clone());
            self.rebuild_sidebar();
            return Err(msg);
        }

        let (leader_group_id, leader_zoom, active_accounts) = {
            let guard = self.ivars().context.borrow();
            let ctx = guard
                .as_ref()
                .ok_or_else(|| "RuntimeContext indisponível".to_string())?;
            let leader = ctx
                .hub
                .find_account(leader_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "conta líder não encontrada".to_string())?;
            if !leader.is_active {
                return Err("a conta líder precisa estar com sessão ativa".to_string());
            }
            let active = ctx.hub.active_accounts().map_err(|e| e.to_string())?;
            (leader.group_id, leader.zoom_percent, active)
        };

        let eligible_in_group: Vec<Uuid> = {
            let webviews = self.ivars().webviews.borrow();
            let popouts = self.ivars().popout_windows.borrow();
            active_accounts
                .iter()
                .filter(|acc| {
                    acc.is_active
                        && acc.group_id == leader_group_id
                        && webviews.contains_key(&acc.id)
                        && !popouts.contains_key(&acc.id)
                })
                .map(|acc| acc.id)
                .collect()
        };

        if eligible_in_group.len() < 2 || !eligible_in_group.contains(&leader_id) {
            let msg = "Para sincronizar controles (⇆), abra ao menos 2 contas do mesmo grupo na grade 2×2."
                .to_string();
            *self.ivars().sidebar_notice.borrow_mut() = Some(msg.clone());
            self.rebuild_sidebar();
            return Err(msg);
        }

        // Encerra sincronização anterior (se houver) antes de promover o novo Líder.
        if self.ivars().input_sync.borrow().is_active() {
            self.deactivate_input_sync("Trocando conta líder da sincronização.");
        }

        // Garante que o grupo do líder esteja em foco na Grade 2×2 (inclusive vindo do modo Foco).
        if self.current_selected_account_id() != Some(leader_id) {
            let _ = self.select_or_activate_account(leader_id)?;
        }
        if self.ivars().view_mode.get() != ViewMode::Grid {
            let _ = self.set_view_mode(ViewMode::Grid, true)?;
        }

        let visible_group_followers: Vec<Uuid> = {
            let active_now = self
                .ivars()
                .context
                .borrow()
                .as_ref()
                .and_then(|ctx| ctx.hub.active_accounts().ok())
                .unwrap_or_default();
            let grid_ids = select_grid_account_ids(&active_now, Some(leader_id));
            let webviews = self.ivars().webviews.borrow();
            let popouts = self.ivars().popout_windows.borrow();
            grid_ids
                .into_iter()
                .filter(|id| {
                    *id != leader_id
                        && webviews.contains_key(id)
                        && !popouts.contains_key(id)
                        && active_now
                            .iter()
                            .any(|acc| acc.id == *id && acc.group_id == leader_group_id)
                })
                .collect()
        };

        let blocked_terms = {
            let mut sync = self.ivars().input_sync.borrow_mut();
            sync.activate(leader_id, leader_group_id, visible_group_followers.clone())?;
            sync.safety_blocked_terms.clone()
        };

        // Igualação automática de zoom das seguidoras ao zoom da Líder.
        for &follower_id in &visible_group_followers {
            let _ = self.set_account_zoom_exact(follower_id, leader_zoom);
        }

        self.push_sync_role_to_webview(leader_id, SyncRole::Leader, &blocked_terms);
        for &follower_id in &visible_group_followers {
            self.push_sync_role_to_webview(follower_id, SyncRole::Follower, &blocked_terms);
        }

        *self.ivars().sidebar_notice.borrow_mut() = None;
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.relayout_views();
        if self.ivars().overlay.get() == MainOverlay::Settings {
            self.rebuild_settings_panel();
        }
        Ok(())
    }

    fn deactivate_input_sync(&self, reason: &str) {
        let (affected, blocked_terms) = {
            let mut sync = self.ivars().input_sync.borrow_mut();
            if !sync.is_active() {
                return;
            }
            let affected = sync.deactivate(reason);
            (affected, sync.safety_blocked_terms.clone())
        };
        for acc_id in affected {
            self.push_sync_role_to_webview(acc_id, SyncRole::Off, &blocked_terms);
        }
        if !self.ivars().is_terminating.get() {
            self.sync_view_mode_controls();
            self.relayout_views();
            if self.ivars().overlay.get() == MainOverlay::Settings {
                self.rebuild_settings_panel();
            }
        }
    }

    /// Reconcilia a sincronização ativa contra o estado atual da grade, grupo e pop-outs.
    /// Desliga automaticamente se sair da Grade, trocar de grupo, destacar/fechar a Líder
    /// ou se não restarem seguidoras.
    pub(super) fn reconcile_input_sync(&self) {
        let (active, sync_group_id, leader_id) = {
            let sync = self.ivars().input_sync.borrow();
            (sync.is_active(), sync.group_id, sync.leader_account_id)
        };
        if !active {
            return;
        }
        if self.ivars().view_mode.get() != ViewMode::Grid {
            self.deactivate_input_sync("Sincronização encerrada ao sair do modo Grade.");
            return;
        }

        let (current_group_id, active_accounts, selected_id, leader_zoom) = {
            let guard = self.ivars().context.borrow();
            match guard.as_ref() {
                Some(ctx) => {
                    let zoom = leader_id
                        .and_then(|id| ctx.hub.find_account(id).ok().flatten())
                        .map(|a| a.zoom_percent)
                        .unwrap_or(DEFAULT_ZOOM_PERCENT);
                    (
                        ctx.hub.current_group_id(),
                        ctx.hub.active_accounts().unwrap_or_default(),
                        ctx.hub.selected_account_id(),
                        zoom,
                    )
                }
                None => (None, Vec::new(), None, DEFAULT_ZOOM_PERCENT),
            }
        };

        if current_group_id.is_some() && current_group_id != sync_group_id {
            self.deactivate_input_sync("Sincronização encerrada ao trocar de grupo de jogo.");
            return;
        }

        let eligible_group_grid_ids: Vec<Uuid> = {
            let grid_ids = select_grid_account_ids(&active_accounts, selected_id);
            let webviews = self.ivars().webviews.borrow();
            let popouts = self.ivars().popout_windows.borrow();
            grid_ids
                .into_iter()
                .filter(|id| {
                    webviews.contains_key(id)
                        && !popouts.contains_key(id)
                        && active_accounts
                            .iter()
                            .any(|acc| acc.id == *id && Some(acc.group_id) == sync_group_id)
                })
                .collect()
        };

        let (outcome, blocked_terms) = {
            let mut sync = self.ivars().input_sync.borrow_mut();
            let outcome = sync.refresh_followers(&eligible_group_grid_ids);
            (outcome, sync.safety_blocked_terms.clone())
        };

        for acc_id in &outcome.removed_account_ids {
            self.push_sync_role_to_webview(*acc_id, SyncRole::Off, &blocked_terms);
        }
        if outcome.still_active {
            for &acc_id in &outcome.added_follower_ids {
                let _ = self.set_account_zoom_exact(acc_id, leader_zoom);
                self.push_sync_role_to_webview(acc_id, SyncRole::Follower, &blocked_terms);
            }
        }
        if !outcome.removed_account_ids.is_empty() || !outcome.added_follower_ids.is_empty() {
            self.sync_view_mode_controls();
            if self.ivars().overlay.get() == MainOverlay::Settings {
                self.rebuild_settings_panel();
            }
        }
    }

    fn input_sync_status_json(&self) -> Value {
        let sync = self.ivars().input_sync.borrow();
        json!({
            "active": sync.is_active(),
            "leader_account_id": sync.leader_account_id.map(|id| id.to_string()),
            "group_id": sync.group_id.map(|id| id.to_string()),
            "follower_ids": sync.follower_ids.iter().map(|id| id.to_string()).collect::<Vec<_>>(),
            "synced_events_count": sync.synced_events_count,
            "blocked_events_count": sync.blocked_events_count,
            "last_blocked_reason": sync.last_blocked_reason,
            "last_deactivation_reason": sync.last_deactivation_reason,
            "safety_blocked_terms": sync.safety_blocked_terms,
        })
    }
}

fn cleanup_webview_script_handlers(active: &ActiveWebView) {
    for name in &active.registered_script_handlers {
        unsafe {
            active
                .user_content_controller
                .removeScriptMessageHandlerForName(&NSString::from_str(name));
        }
    }
    unsafe {
        active.user_content_controller.removeAllUserScripts();
    }
}

fn evaluate_in_page_world(webview: &WKWebView, script: &str) {
    let mtm = MainThreadMarker::from(webview);
    let world = unsafe { WKContentWorld::pageWorld(mtm) };
    let ns_script = NSString::from_str(script);
    unsafe {
        webview.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
            &ns_script, None, &world, None,
        );
    }
}

/// Aplica mute a uma `WKWebView` usando `_setPageMuted:` (quando disponível) e fallback JS
/// para `<audio>`, `<video>` e `AudioContext` (WebAudio).
fn apply_webview_mute(webview: &WKWebView, muted: bool) {
    let sel = sel!(_setPageMuted:);
    let responds: bool = unsafe { msg_send![webview, respondsToSelector: sel] };
    if responds {
        // `_setPageMuted:` recebe `_WKMediaMutedState` (`NSUInteger` / `usize`):
        // 0 = `_WKMediaNoneMuted`, 1 = `_WKMediaAudioMuted`.
        let muted_state: usize = if muted { 1 } else { 0 };
        unsafe {
            let _: () = msg_send![webview, _setPageMuted: muted_state];
        }
    }

    let script = if muted {
        MUTE_WEBVIEW_JS_ON
    } else {
        MUTE_WEBVIEW_JS_OFF
    };
    let mtm = MainThreadMarker::from(webview);
    let world = unsafe { WKContentWorld::defaultClientWorld(mtm) };
    let ns_script = NSString::from_str(script);
    unsafe {
        webview.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
            &ns_script, None, &world, None,
        );
    }
}

const MUTE_WEBVIEW_JS_ON: &str = r#"(function(){try{
  window.__idleHubMuted=true;
  if(!window.__idleHubAudioPatched){
    window.__idleHubAudioPatched=true;
    window.__idleHubAudioContexts=[];
    var AC=window.AudioContext||window.webkitAudioContext;
    if(AC){
      var OrigAC=AC;
      var Wrapped=function(){
        var ctx=new (Function.prototype.bind.apply(OrigAC,[null].concat(Array.prototype.slice.call(arguments))))();
        try{window.__idleHubAudioContexts.push(ctx);if(window.__idleHubMuted&&ctx.suspend){ctx.suspend().catch(function(){});}}catch(_){}
        return ctx;
      };
      Wrapped.prototype=OrigAC.prototype;
      if(window.AudioContext)window.AudioContext=Wrapped;
      if(window.webkitAudioContext)window.webkitAudioContext=Wrapped;
    }
  }
  document.querySelectorAll('audio,video').forEach(function(el){try{el.muted=true;}catch(_){}});
  (window.__idleHubAudioContexts||[]).forEach(function(ctx){try{if(ctx&&ctx.suspend)ctx.suspend().catch(function(){});}catch(_){}});
}catch(_){}})();"#;

const MUTE_WEBVIEW_JS_OFF: &str = r#"(function(){try{
  window.__idleHubMuted=false;
  document.querySelectorAll('audio,video').forEach(function(el){try{el.muted=false;}catch(_){}});
  (window.__idleHubAudioContexts||[]).forEach(function(ctx){try{if(ctx&&ctx.resume)ctx.resume().catch(function(){});}catch(_){}});
}catch(_){}})();"#;

fn serialize_group_view(
    group_view: &GameGroupView,
    webviews: &HashMap<Uuid, ActiveWebView>,
    recovery: &RecoveryManager,
) -> Value {
    let accounts_json: Vec<Value> = group_view
        .accounts
        .iter()
        .map(|acc| {
            let wv = webviews.get(&acc.id);
            let health = recovery.health_snapshot(acc.id);
            let opened_at = recovery.session_opened_at(acc.id);
            let elapsed = opened_at.map(|at| (unix_now() - at).max(0));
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
                    let web_pid = match webkit_process(&entry.webview, WebKitProcess::WebContent) {
                        crate::memory::ProcessLookup::Pid(pid) => pid,
                        _ => 0,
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
                "zoom_percent": acc.zoom_percent,
                "is_muted": acc.is_muted,
                "has_webview": has_webview,
                "webview_instance_id": webview_instance_id,
                "webview_hidden": webview_hidden,
                "webview_frame": webview_frame,
                "web_content_pid": web_pid,
                "health_state": health.status_key,
                "health_label": health.display_label,
                "attention_kind": health.state.attention_kind().map(|k| k.as_str()),
                "needs_attention": health.needs_attention,
                "is_reconnecting": health.is_reconnecting,
                "reconnect_attempt": health.attempt,
                "reconnect_max_attempts": health.max_attempts,
                "next_retry_delay_ms": health.next_retry_delay_ms,
                "last_error": health.last_error,
                "last_http_status": health.last_http_status,
                "session_opened_at": opened_at,
                "session_elapsed_secs": elapsed,
                "session_label": elapsed.map(crate::recovery::format_session_elapsed),
                "session_spoken": elapsed.map(crate::recovery::spoken_session_elapsed),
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

fn key_event(
    window: &NSWindow,
    kind: NSEventType,
    key: &str,
    modifiers: &[String],
) -> Result<Retained<NSEvent>, String> {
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
    NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        kind,
        NSPoint::new(0.0, 0.0),
        flags,
        NSProcessInfo::processInfo().systemUptime(),
        window.windowNumber(),
        None,
        &ns_chars,
        &ns_chars,
        false,
        macos_keycode_for_key(key),
    )
    .ok_or_else(|| "falha ao construir NSEvent de teclado".to_string())
}

/// Segue `nextKeyView` a partir de `start` até voltar a ele (no máximo 8 passos).
fn describe_key_view_chain(start: &NSView, identify: impl Fn(&NSView) -> String) -> Vec<String> {
    let mut chain = Vec::new();
    let mut current: Option<Retained<NSView>> = Some(objc2::Message::retain(start));
    for _ in 0..8 {
        let Some(view) = current else {
            break;
        };
        chain.push(identify(&view));
        let next = unsafe { view.nextKeyView() };
        if next
            .as_ref()
            .is_some_and(|next_view| std::ptr::eq(&**next_view, start))
        {
            break;
        }
        current = next;
    }
    chain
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
        "y" => 16,
        "z" => 6,
        "1" => 18,
        "2" => 19,
        "3" => 20,
        "4" => 21,
        "[" => 33,
        "]" => 30,
        "\u{1b}" => 53,
        "\r" => 36,
        "\u{f702}" => 123,
        "\u{f703}" => 124,
        "\t" => 48,
        " " => 49,
        _ => 0,
    }
}

/// Perfil WebKit consultado por `web_panel_cookie_for_testing`.
struct CookieProbe {
    kind: &'static str,
    account_id: Option<Uuid>,
    data_store_uuid: Uuid,
    store: Retained<WKWebsiteDataStore>,
}

/// Cookie persistente (expira em um ano) de `topidle.com`, só para testes. Usa
/// `Expires`: `Max-Age` só vale para cookies da versão 1 e, sem ela, o cookie
/// seria de sessão e nunca iria para o disco.
fn persistent_test_cookie(name: &str, value: &str) -> Option<Retained<NSHTTPCookie>> {
    let keys: [&NSString; 6] = unsafe {
        [
            NSHTTPCookieName,
            NSHTTPCookieValue,
            NSHTTPCookieDomain,
            NSHTTPCookiePath,
            NSHTTPCookieSecure,
            NSHTTPCookieExpires,
        ]
    };
    let texts = [name, value, crate::topidle::TOPIDLE_HOST, "/", "TRUE"].map(NSString::from_str);
    let expires = NSDate::dateWithTimeIntervalSinceNow(365.0 * 24.0 * 3600.0);
    let mut objects: Vec<&AnyObject> = texts.iter().map(|v| -> &AnyObject { v }).collect();
    objects.push(&expires);
    let properties = NSDictionary::from_slices(&keys, &objects);
    unsafe { NSHTTPCookie::cookieWithProperties(&properties) }
}

/// Procura o cookie `name` em cada perfil (do fim de `remaining` para o começo) e
/// responde com o resultado de todos.
fn probe_cookie(
    mut remaining: Vec<CookieProbe>,
    name: String,
    results: Vec<Value>,
    reply_tx: mpsc::Sender<ControlResponse>,
) {
    let Some(probe) = remaining.pop() else {
        let _ = reply_tx.send(ControlResponse::ok(json!({
            "name": name,
            "profiles": results,
        })));
        return;
    };
    let cookie_store = unsafe { probe.store.httpCookieStore() };
    let CookieProbe {
        kind,
        account_id,
        data_store_uuid,
        ..
    } = probe;
    let pending = Cell::new(Some((remaining, name, results, reply_tx)));
    let fetched = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
        let Some((remaining, name, mut results, reply_tx)) = pending.take() else {
            return;
        };
        let cookies = unsafe { cookies.as_ref() };
        let found = cookies
            .iter()
            .find(|cookie| cookie.name().to_string() == name);
        results.push(json!({
            "kind": kind,
            "account_id": account_id.map(|id| id.to_string()),
            "data_store_uuid": data_store_uuid.to_string(),
            "has_cookie": found.is_some(),
            "value": found.as_ref().map(|cookie| cookie.value().to_string()),
            "domain": found.as_ref().map(|cookie| cookie.domain().to_string()),
            "session_only": found.as_ref().map(|cookie| cookie.isSessionOnly()),
        }));
        probe_cookie(remaining, name, results, reply_tx);
    });
    unsafe { cookie_store.getAllCookies(&fetched) };
}

fn opened_link_response(result: Result<OpenedTopIdleLink, String>) -> ControlResponse {
    match result {
        Ok(link) => ControlResponse::ok(json!({
            "opened_url": link.url,
            "opened_in": link.target.as_str(),
            "default_browser_app_path": link.default_browser_app_path,
        })),
        Err(message) => ControlResponse::err(message),
    }
}

/// Posiciona o painel do catálogo na área principal (criação e redimensionamento).
fn layout_catalog_panel(controls: &CatalogControls, bounds: NSRect) {
    let w = bounds.size.width.max(480.0);
    let h = bounds.size.height.max(300.0);
    controls.overlay.setFrame(bounds);
    // Título, resumo e botões acompanham a largura pelo autoresizing do cabeçalho.
    controls.header_bar.setFrame(NSRect::new(
        NSPoint::new(0.0, h - SCREEN_HEADER_HEIGHT),
        NSSize::new(w, SCREEN_HEADER_HEIGHT),
    ));
    controls.scroll_view.setFrame(NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(w, (h - SCREEN_HEADER_HEIGHT).max(120.0)),
    ));
}

/// Estimativa de linhas de um texto com quebra automática (fonte de 11 pt),
/// para reservar a altura da ficha antes de montar a lista.
fn estimate_wrapped_lines(text: &str, width: f64, max_lines: usize) -> usize {
    if text.trim().is_empty() {
        return 0;
    }
    let chars_per_line = (width / 6.0).floor().max(20.0) as usize;
    text.chars()
        .count()
        .div_ceil(chars_per_line)
        .clamp(1, max_lines)
}

/// Cartão centrado na área, com margem mínima `SPACE_5` quando a área é menor que ele.
fn centered_card_rect(bounds: NSRect, width: f64, height: f64) -> NSRect {
    NSRect::new(
        NSPoint::new(
            ((bounds.size.width - width) * 0.5)
                .max(theme::SPACE_5)
                .round(),
            ((bounds.size.height - height) * 0.5)
                .max(theme::SPACE_5)
                .round(),
        ),
        NSSize::new(width, height),
    )
}

fn parse_account_id(raw: &str) -> Result<Uuid, String> {
    Uuid::parse_str(raw).map_err(|_| "account_id UUID inválido".to_string())
}

/// Devolve o id na posição do `tag` do controle que disparou a ação.
///
/// O `Ref` do `RefCell` termina aqui, antes de a ação rodar. Lido direto no
/// `if let`, ele continuaria vivo no corpo do bloco, e a ação que reconstrói a
/// barra lateral, o menu de status ou o histórico pediria `borrow_mut` na mesma
/// lista e o app encerraria com "RefCell already borrowed".
fn id_for_sender_tag(ids: &RefCell<Vec<Uuid>>, sender: Option<&AnyObject>) -> Option<Uuid> {
    let tag: isize = unsafe { msg_send![sender?, tag] };
    let index = usize::try_from(tag).ok()?;
    ids.borrow().get(index).copied()
}

/// Copia a senha marcada como conteúdo sensível e devolve o `changeCount` resultante,
/// usado para limpar a área de transferência só se ninguém a alterou depois.
fn copy_secret_to_pasteboard(secret: &str) -> NSInteger {
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();
    unsafe {
        pasteboard.setString_forType(&NSString::from_str(secret), NSPasteboardTypeString);
        pasteboard.setData_forType(
            Some(&NSData::new()),
            &NSString::from_str(CONCEALED_PASTEBOARD_TYPE),
        );
    }
    pasteboard.changeCount()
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
    bx.setCornerRadius(theme::radius(corner_radius));
    bx
}

fn make_label(
    mtm: MainThreadMarker,
    text: &str,
    frame: NSRect,
    kind: theme::Type,
    color: theme::Color,
) -> Retained<NSTextField> {
    let field = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    field.setFrame(frame);
    field.setFont(Some(&kind.font()));
    field.setTextColor(Some(&color.color()));
    field
}

fn make_wrapping_label(
    mtm: MainThreadMarker,
    text: &str,
    frame: NSRect,
    kind: theme::Type,
    color: theme::Color,
) -> Retained<NSTextField> {
    let field = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    field.setFrame(frame);
    field.setFont(Some(&kind.font()));
    field.setTextColor(Some(&color.color()));
    field.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
    field
}

/// Rótulo com fonte e cor já resolvidas (barra lateral e Grade, que compõem as fontes de
/// `theme` com algarismos tabulares e tamanhos próprios da lista).
fn make_label_with(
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

fn make_wrapping_label_with(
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
    theme::style_text_field(&field);
    field.setPlaceholderString(Some(&NSString::from_str(placeholder)));
    field
}

const DATA_STORE_REMOVAL_ATTEMPTS: u32 = 10;

/// Apaga do disco o perfil de uma conta excluída. O WebKit recusa enquanto a WebView recém-fechada
/// não solta o perfil, o que leva alguns instantes: tenta de novo a cada 2 s.
fn remove_data_store(mtm: MainThreadMarker, store: Uuid, attempts_left: u32) {
    let completion = RcBlock::new(move |err: *mut NSError| {
        let Some(err) = (unsafe { err.as_ref() }) else {
            return;
        };
        if attempts_left <= 1 {
            eprintln!(
                "[idle-hub] falha ao remover dados da conta excluída: {}",
                err.localizedDescription()
            );
            return;
        }
        let retry = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            if let Some(mtm) = MainThreadMarker::new() {
                remove_data_store(mtm, store, attempts_left - 1);
            }
        });
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(2.0, false, &retry) };
    });
    unsafe {
        WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(
            &nsuuid_from_uuid(store),
            &completion,
            mtm,
        );
    }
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

fn health_prefix(state: &SessionHealthState, is_active: bool) -> &'static str {
    if !is_active {
        return "○";
    }
    match state {
        SessionHealthState::Closed => "○",
        SessionHealthState::Connecting => "◔",
        SessionHealthState::Active => "●",
        SessionHealthState::Reconnecting { .. } => "↻",
        SessionHealthState::AttentionRequired { .. } => "⚠",
    }
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn format_unix_time_utc_short(ts: i64) -> String {
    let secs_in_day = ts.rem_euclid(86_400);
    let h = secs_in_day / 3_600;
    let m = (secs_in_day % 3_600) / 60;
    let s = secs_in_day % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

const AUTH_INSPECT_JS: &str = r#"(() => {
  const isVisible = (el) => {
    if (!el) return false;
    const style = window.getComputedStyle(el);
    if (!style || style.display === 'none' || style.visibility === 'hidden' || style.opacity === '0') {
      return false;
    }
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
  };
  const pwInputs = Array.from(document.querySelectorAll('input[type="password"]'));
  const visiblePw = pwInputs.filter(isVisible);
  const hasVisiblePassword = visiblePw.length > 0;
  let hasLoginFormContext = false;
  if (hasVisiblePassword) {
    const loginRe = /(login|log in|sign in|signin|entrar|acessar|autentica|password|senha|session|sess[aã]o|account|conta)/i;
    hasLoginFormContext = visiblePw.some((el) => {
      const form = el.closest('form, [role="dialog"], .login, .auth, main, body');
      const txt = form ? (form.innerText || '').slice(0, 600) : '';
      const action = form && form.getAttribute ? (form.getAttribute('action') || '') : '';
      const hasUserInput = form
        ? Boolean(form.querySelector('input[type="email"], input[type="text"], input[name*="user" i], input[name*="mail" i], input[name*="login" i]'))
        : false;
      return hasUserInput || loginRe.test(txt) || loginRe.test(action) || loginRe.test(document.title || '');
    });
  }
  const alertNodes = Array.from(
    document.querySelectorAll('h1, h2, [role="alert"], .alert, .error, .session-expired, [data-session-state]')
  );
  const alertTexts = [];
  for (const node of alertNodes.slice(0, 20)) {
    if (isVisible(node)) {
      const t = (node.innerText || node.textContent || '').trim();
      if (t) alertTexts.push(t.slice(0, 160));
    }
  }
  const explicitState =
    (document.documentElement && document.documentElement.getAttribute('data-session-state')) ||
    (document.body && document.body.getAttribute('data-session-state')) ||
    (document.querySelector('meta[name="idle-hub-session-state"]') &&
      document.querySelector('meta[name="idle-hub-session-state"]').getAttribute('content')) ||
    null;
  return JSON.stringify({
    current_url: location.href,
    has_visible_password_input: hasVisiblePassword,
    has_login_form_context: hasLoginFormContext,
    page_title: (document.title || '').slice(0, 200),
    visible_alert_text: alertTexts.join(' | ').slice(0, 500),
    explicit_session_state: explicitState
  });
})()"#;

const WAKE_HEALTH_PROBE_JS: &str = r#"
const controller = new AbortController();
const timeoutId = setTimeout(() => controller.abort(), 5000);
let fetchStatus = null;
let finalUrl = location.href;
let fetchError = null;
try {
  const resp = await fetch(location.href, {
    method: 'GET',
    credentials: 'same-origin',
    cache: 'no-store',
    redirect: 'follow',
    signal: controller.signal
  });
  fetchStatus = resp.status;
  finalUrl = resp.url || location.href;
  if (resp.body && typeof resp.body.cancel === 'function') {
    try { await resp.body.cancel(); } catch (_) {}
  }
} catch (err) {
  fetchError = String(err && err.message ? err.message : err);
} finally {
  clearTimeout(timeoutId);
}
const isVisible = (el) => {
  if (!el) return false;
  const style = window.getComputedStyle(el);
  if (!style || style.display === 'none' || style.visibility === 'hidden' || style.opacity === '0') {
    return false;
  }
  const r = el.getBoundingClientRect();
  return r.width > 0 && r.height > 0;
};
const pwInputs = Array.from(document.querySelectorAll('input[type="password"]'));
const visiblePw = pwInputs.filter(isVisible);
const hasVisiblePassword = visiblePw.length > 0;
let hasLoginFormContext = false;
if (hasVisiblePassword) {
  const loginRe = /(login|log in|sign in|signin|entrar|acessar|autentica|password|senha|session|sess[aã]o|account|conta)/i;
  hasLoginFormContext = visiblePw.some((el) => {
    const form = el.closest('form, [role="dialog"], .login, .auth, main, body');
    const txt = form ? (form.innerText || '').slice(0, 600) : '';
    const action = form && form.getAttribute ? (form.getAttribute('action') || '') : '';
    const hasUserInput = form
      ? Boolean(form.querySelector('input[type="email"], input[type="text"], input[name*="user" i], input[name*="mail" i], input[name*="login" i]'))
      : false;
    return hasUserInput || loginRe.test(txt) || loginRe.test(action) || loginRe.test(document.title || '');
  });
}
const alertNodes = Array.from(
  document.querySelectorAll('h1, h2, [role="alert"], .alert, .error, .session-expired, [data-session-state]')
);
const alertTexts = [];
for (const node of alertNodes.slice(0, 20)) {
  if (isVisible(node)) {
    const t = (node.innerText || node.textContent || '').trim();
    if (t) alertTexts.push(t.slice(0, 160));
  }
}
const explicitState =
  (document.documentElement && document.documentElement.getAttribute('data-session-state')) ||
  (document.body && document.body.getAttribute('data-session-state')) ||
  (document.querySelector('meta[name="idle-hub-session-state"]') &&
    document.querySelector('meta[name="idle-hub-session-state"]').getAttribute('content')) ||
  null;
return JSON.stringify({
  fetch_status: fetchStatus,
  final_url: finalUrl,
  fetch_error: fetchError,
  dom: {
    current_url: finalUrl,
    has_visible_password_input: hasVisiblePassword,
    has_login_form_context: hasLoginFormContext,
    page_title: (document.title || '').slice(0, 200),
    visible_alert_text: alertTexts.join(' | ').slice(0, 500),
    explicit_session_state: explicitState
  }
});
"#;

fn parse_js_auth_snapshot(result: *mut AnyObject) -> Option<PageAuthSnapshot> {
    if result.is_null() {
        return None;
    }
    let obj_ref = unsafe { &*result };
    let desc: Retained<NSString> = unsafe { msg_send![obj_ref, description] };
    serde_json::from_str::<PageAuthSnapshot>(&desc.to_string()).ok()
}

fn evaluate_wake_probe_js_result(
    result: *mut AnyObject,
    original_url: &str,
    had_healthy_load: bool,
) -> WakeProbeResult {
    if result.is_null() {
        return WakeProbeResult::Failed("Sonda de retomada retornou vazio".to_string());
    }
    let obj_ref = unsafe { &*result };
    let desc: Retained<NSString> = unsafe { msg_send![obj_ref, description] };
    let Ok(parsed) = serde_json::from_str::<Value>(&desc.to_string()) else {
        return WakeProbeResult::Failed("Resposta inválida da sonda de retomada".to_string());
    };

    if let Some(err) = parsed.get("fetch_error").and_then(Value::as_str) {
        if !err.is_empty() {
            return WakeProbeResult::Failed(format!(
                "Conectividade indisponível ao acordar: {err}"
            ));
        }
    }

    let fetch_status = parsed
        .get("fetch_status")
        .and_then(Value::as_u64)
        .and_then(|v| u16::try_from(v).ok());

    if fetch_status == Some(401) {
        return WakeProbeResult::LoginRequired(LoginRequiredReason::HttpUnauthorized);
    }

    if let Some(status) = fetch_status {
        if is_recoverable_http_status(status) {
            return WakeProbeResult::Failed(format!("HTTP {status} após retomada"));
        }
    }

    let mut dom_snapshot = parsed
        .get("dom")
        .cloned()
        .and_then(|v| serde_json::from_value::<PageAuthSnapshot>(v).ok())
        .unwrap_or_default();
    if let Some(final_url) = parsed.get("final_url").and_then(Value::as_str) {
        dom_snapshot.current_url = final_url.to_string();
    }
    dom_snapshot.http_status = fetch_status;

    if let Some(reason) = detect_login_required(original_url, had_healthy_load, &dom_snapshot) {
        return WakeProbeResult::LoginRequired(reason);
    }

    WakeProbeResult::Healthy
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
    theme::set_active_design_theme(hub.settings().design_theme);

    let store: Arc<dyn DeviceCredentialStore> =
        Arc::new(MacOsKeychainStore::new(config.keychain_service.clone()));
    let mut login_vault = LoginVault::new(Arc::new(MacOsGameLoginStore::new(
        config.login_vault_service.clone(),
    )));
    let account_ids = hub
        .sidebar_groups()
        .map_err(|err| format!("falha ao listar contas: {err}"))?
        .into_iter()
        .flat_map(|group| group.accounts.into_iter().map(|account| account.id));
    if let Err(err) = login_vault.refresh_index(account_ids) {
        // Sem o índice, a sidebar só não marca as contas com login; o cofre segue utilizável.
        eprintln!("Aviso: não foi possível consultar o cofre de logins nas Chaves do macOS: {err}");
    }
    let hub_client: Arc<dyn HubApiClient> = Arc::new(NsUrlSessionHubClient::new());
    let activation = ActivationManager::new(
        store,
        hub_client,
        config.hub_url.clone(),
        config.device_name.clone(),
    );

    let (command_tx, command_rx) = mpsc::channel();
    let (link_event_tx, link_event_rx) = mpsc::channel();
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
        login_vault,
        command_rx,
        link_event_tx,
        link_event_rx,
        _control_server: control_server,
    };

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);

    let delegate = AppDelegate::new(mtm, context, activation);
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

/// Cartão das telas (`theme::style_card`).
fn make_card(mtm: MainThreadMarker, frame: NSRect, radius: f64) -> Retained<NSBox> {
    let card = make_custom_box(mtm, frame, &theme::SURFACE.color(), radius);
    theme::style_card(&card, radius);
    card
}

/// Aviso com tom (`theme::style_notice`): caixa com o rótulo de texto corrido dentro, recuado
/// `SPACE_3` nas laterais e `SPACE_2` em cima e embaixo.
fn make_notice(
    mtm: MainThreadMarker,
    frame: NSRect,
    tone: theme::Tone,
) -> (Retained<NSBox>, Retained<NSTextField>) {
    let notice = make_custom_box(mtm, frame, &tone.fill().color(), theme::RADIUS_LG);
    let label = make_wrapping_label(
        mtm,
        "",
        NSRect::new(
            NSPoint::new(theme::SPACE_3, theme::SPACE_2),
            NSSize::new(
                frame.size.width - 2.0 * theme::SPACE_3,
                frame.size.height - 2.0 * theme::SPACE_2,
            ),
        ),
        theme::Type::Body,
        tone.text(),
    );
    label.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    notice.addSubview(&label);
    theme::style_notice(&notice, &label, tone);
    (notice, label)
}

/// Linha divisória horizontal de 1 pt (`border-b`).
fn make_hairline(mtm: MainThreadMarker, frame: NSRect) -> Retained<NSBox> {
    make_custom_box(mtm, frame, &theme::BORDER.border(), 0.0)
}

/// Enfileira botões da direita para a esquerda a partir de `right`, cada um na largura do
/// título, com `SPACE_2` entre eles.
fn place_buttons_right(buttons: &[&theme::Button], right: f64, y: f64) {
    let mut x = right;
    for button in buttons {
        let width = button.fitting_width();
        x -= width;
        button.setFrame(NSRect::new(
            NSPoint::new(x, y),
            NSSize::new(width, theme::CONTROL_HEIGHT),
        ));
        x -= theme::SPACE_2;
    }
}

/// Pilha vertical de cima para baixo (coordenadas não invertidas do AppKit): cada `take`
/// reserva a altura pedida abaixo do item anterior e deixa o espaçamento depois.
struct Column {
    x: f64,
    width: f64,
    top: f64,
}

impl Column {
    fn new(x: f64, width: f64, top: f64) -> Self {
        Self { x, width, top }
    }

    fn take(&mut self, height: f64, gap: f64) -> NSRect {
        self.top -= height;
        let rect = NSRect::new(
            NSPoint::new(self.x, self.top),
            NSSize::new(self.width, height),
        );
        self.top -= gap;
        rect
    }
}

/// Constrói `NSUUID` a partir de string canônica para evitar incompatibilidade de encoding
/// em `NSUUID::from_bytes` sob `objc2` em builds debug no macOS.
fn nsuuid_from_uuid(uuid: Uuid) -> Retained<NSUUID> {
    let raw = NSString::from_str(&uuid.to_string());
    NSUUID::initWithUUIDString(NSUUID::alloc(), &raw)
        .expect("UUID canônico deve ser aceito por NSUUID::initWithUUIDString")
}

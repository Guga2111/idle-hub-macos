use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationKind {
    ReconnectExhausted,
    LoginRequired,
}

impl NotificationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReconnectExhausted => "reconnect_exhausted",
            Self::LoginRequired => "login_required",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationRequest {
    pub account_id: Uuid,
    pub game_name: String,
    pub account_name: String,
    pub data_store_uuid: Uuid,
    pub kind: NotificationKind,
    pub title: String,
    pub subtitle: String,
    pub body: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationBackend {
    UserNotifications,
    NsUserNotificationCenter,
    FallbackUnbundled,
    Mock,
}

impl NotificationBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UserNotifications => "user_notifications",
            Self::NsUserNotificationCenter => "ns_user_notification_center",
            Self::FallbackUnbundled => "fallback_unbundled",
            Self::Mock => "mock",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::UserNotifications => "UNUserNotificationCenter (macOS)",
            Self::NsUserNotificationCenter => "NSUserNotificationCenter (fallback macOS)",
            Self::FallbackUnbundled => "Fallback local (binário fora de bundle .app)",
            Self::Mock => "Simulado (testes)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationPermissionState {
    Unknown,
    NotDetermined,
    Authorized,
    Provisional,
    Denied,
    UnbundledBinary,
}

impl NotificationPermissionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::NotDetermined => "not_determined",
            Self::Authorized => "authorized",
            Self::Provisional => "provisional",
            Self::Denied => "denied",
            Self::UnbundledBinary => "unbundled_binary",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Unknown => "Desconhecida",
            Self::NotDetermined => "Aguardando permissão",
            Self::Authorized => "Autorizada",
            Self::Provisional => "Provisória",
            Self::Denied => "Negada no macOS",
            Self::UnbundledBinary => "Sem bundle .app assinado (fallback)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationRecord {
    pub id: String,
    pub account_id: Uuid,
    pub game_name: String,
    pub account_name: String,
    pub kind: NotificationKind,
    pub title: String,
    pub subtitle: String,
    pub body: String,
    pub backend: NotificationBackend,
    pub permission_state: NotificationPermissionState,
    pub delivery_status: String,
    pub fallback_reason: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationCenterStatus {
    pub backend: NotificationBackend,
    pub bundle_is_app: bool,
    pub bundle_identifier: Option<String>,
    pub bundle_path: Option<String>,
    pub permission_state: NotificationPermissionState,
    pub fallback_reason: Option<String>,
    pub dispatched_count: usize,
    pub records: Vec<NotificationRecord>,
}

pub trait NotificationSink {
    fn dispatch(&mut self, request: &NotificationRequest) -> NotificationRecord;
    fn status(&self) -> NotificationCenterStatus;
}

/// Implementação determinística em memória para testes automatizados.
#[derive(Debug, Default)]
pub struct RecordingNotificationSink {
    records: Vec<NotificationRecord>,
}

impl RecordingNotificationSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn records(&self) -> &[NotificationRecord] {
        &self.records
    }
}

impl NotificationSink for RecordingNotificationSink {
    fn dispatch(&mut self, request: &NotificationRequest) -> NotificationRecord {
        let record = NotificationRecord {
            id: format!("mock-notif-{}", self.records.len() + 1),
            account_id: request.account_id,
            game_name: request.game_name.clone(),
            account_name: request.account_name.clone(),
            kind: request.kind,
            title: request.title.clone(),
            subtitle: request.subtitle.clone(),
            body: request.body.clone(),
            backend: NotificationBackend::Mock,
            permission_state: NotificationPermissionState::Authorized,
            delivery_status: "delivered".to_string(),
            fallback_reason: None,
            created_at: request.created_at,
        };
        self.records.push(record.clone());
        record
    }

    fn status(&self) -> NotificationCenterStatus {
        NotificationCenterStatus {
            backend: NotificationBackend::Mock,
            bundle_is_app: true,
            bundle_identifier: Some("com.idlehub.macos".to_string()),
            bundle_path: Some("/Applications/Idle Hub.app".to_string()),
            permission_state: NotificationPermissionState::Authorized,
            fallback_reason: None,
            dispatched_count: self.records.len(),
            records: self.records.clone(),
        }
    }
}

#[cfg(target_os = "macos")]
pub use macos_impl::MacOsNotificationCenter;

#[cfg(target_os = "macos")]
mod macos_impl {
    use std::path::Path;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2::{define_class, msg_send, MainThreadOnly};
    use objc2_foundation::{
        MainThreadMarker, NSBundle, NSError, NSInteger, NSObject, NSObjectProtocol, NSString,
        NSUInteger,
    };

    use super::*;

    const UN_AUTH_OPTION_BADGE: NSUInteger = 1 << 0;
    const UN_AUTH_OPTION_SOUND: NSUInteger = 1 << 1;
    const UN_AUTH_OPTION_ALERT: NSUInteger = 1 << 2;

    const UN_PRESENTATION_SOUND: NSUInteger = 1 << 1;
    const UN_PRESENTATION_LIST: NSUInteger = 1 << 3;
    const UN_PRESENTATION_BANNER: NSUInteger = 1 << 4;

    const MAX_RECORDS: usize = 100;

    #[derive(Debug, Clone)]
    struct SharedNotificationState {
        backend: NotificationBackend,
        bundle_is_app: bool,
        bundle_identifier: Option<String>,
        bundle_path: Option<String>,
        permission_state: NotificationPermissionState,
        fallback_reason: Option<String>,
        records: Vec<NotificationRecord>,
    }

    define_class!(
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        struct ForegroundNotificationDelegate;

        unsafe impl NSObjectProtocol for ForegroundNotificationDelegate {}

        impl ForegroundNotificationDelegate {
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present_notification(
                &self,
                _center: &AnyObject,
                _notification: &AnyObject,
                completion_handler: &block2::DynBlock<dyn Fn(NSUInteger)>,
            ) {
                completion_handler.call((
                    UN_PRESENTATION_BANNER | UN_PRESENTATION_LIST | UN_PRESENTATION_SOUND,
                ));
            }
        }
    );

    impl ForegroundNotificationDelegate {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(());
            unsafe { msg_send![super(this), init] }
        }
    }

    pub struct MacOsNotificationCenter {
        state: Arc<Mutex<SharedNotificationState>>,
        un_center: Option<Retained<AnyObject>>,
        _delegate: Option<Retained<ForegroundNotificationDelegate>>,
    }

    impl MacOsNotificationCenter {
        pub fn new(mtm: MainThreadMarker) -> Self {
            let bundle = NSBundle::mainBundle();
            let bundle_path = bundle.bundlePath().to_string();
            let bundle_identifier = bundle.bundleIdentifier().map(|s| s.to_string());
            let bundle_is_app = is_real_app_bundle(&bundle_path, bundle_identifier.as_deref());

            if bundle_is_app {
                if let Some(center) = get_un_user_notification_center() {
                    let delegate = ForegroundNotificationDelegate::new(mtm);
                    unsafe {
                        let _: () = msg_send![&*center, setDelegate: &*delegate];
                    }

                    let state = Arc::new(Mutex::new(SharedNotificationState {
                        backend: NotificationBackend::UserNotifications,
                        bundle_is_app: true,
                        bundle_identifier,
                        bundle_path: Some(bundle_path),
                        permission_state: NotificationPermissionState::NotDetermined,
                        fallback_reason: None,
                        records: Vec::new(),
                    }));

                    request_un_authorization(&center, Arc::clone(&state));
                    refresh_un_settings(&center, Arc::clone(&state));

                    return Self {
                        state,
                        un_center: Some(center),
                        _delegate: Some(delegate),
                    };
                }
            }

            let has_legacy_center = get_legacy_ns_user_notification_center().is_some();
            let (backend, fallback_reason) = if has_legacy_center {
                (
                    NotificationBackend::NsUserNotificationCenter,
                    Some(
                        "Binário executado fora de um bundle .app assinado; UNUserNotificationCenter exige bundle .app. Usando fallback NSUserNotificationCenter com registro local."
                            .to_string(),
                    ),
                )
            } else {
                (
                    NotificationBackend::FallbackUnbundled,
                    Some(
                        "Binário executado fora de um bundle .app assinado; UNUserNotificationCenter exige bundle .app. Alerta registrado no histórico e na interface nativa."
                            .to_string(),
                    ),
                )
            };

            let state = Arc::new(Mutex::new(SharedNotificationState {
                backend,
                bundle_is_app: false,
                bundle_identifier,
                bundle_path: Some(bundle_path),
                permission_state: NotificationPermissionState::UnbundledBinary,
                fallback_reason,
                records: Vec::new(),
            }));

            Self {
                state,
                un_center: None,
                _delegate: None,
            }
        }
    }

    impl NotificationSink for MacOsNotificationCenter {
        fn dispatch(&mut self, request: &NotificationRequest) -> NotificationRecord {
            let notif_id = format!(
                "idle-hub-{}-{}",
                request.kind.as_str(),
                Uuid::new_v4().simple()
            );

            let (backend, permission_state, fallback_reason) = {
                let guard = self.state.lock().expect("notification mutex poisoned");
                (
                    guard.backend,
                    guard.permission_state,
                    guard.fallback_reason.clone(),
                )
            };

            let delivery_status = if let Some(ref center) = self.un_center {
                let dispatched =
                    post_un_notification(center, &notif_id, request, Arc::clone(&self.state));
                if dispatched {
                    match permission_state {
                        NotificationPermissionState::Denied => "denied".to_string(),
                        _ => "scheduled".to_string(),
                    }
                } else {
                    "error".to_string()
                }
            } else if backend == NotificationBackend::NsUserNotificationCenter {
                if post_legacy_ns_notification(request) {
                    "fallback_ns_user_notification".to_string()
                } else {
                    "fallback_recorded".to_string()
                }
            } else {
                "fallback_recorded".to_string()
            };

            let record = NotificationRecord {
                id: notif_id,
                account_id: request.account_id,
                game_name: request.game_name.clone(),
                account_name: request.account_name.clone(),
                kind: request.kind,
                title: request.title.clone(),
                subtitle: request.subtitle.clone(),
                body: request.body.clone(),
                backend,
                permission_state,
                delivery_status,
                fallback_reason,
                created_at: request.created_at,
            };

            let mut guard = self.state.lock().expect("notification mutex poisoned");
            guard.records.push(record.clone());
            if guard.records.len() > MAX_RECORDS {
                let overflow = guard.records.len() - MAX_RECORDS;
                guard.records.drain(0..overflow);
            }
            record
        }

        fn status(&self) -> NotificationCenterStatus {
            let guard = self.state.lock().expect("notification mutex poisoned");
            NotificationCenterStatus {
                backend: guard.backend,
                bundle_is_app: guard.bundle_is_app,
                bundle_identifier: guard.bundle_identifier.clone(),
                bundle_path: guard.bundle_path.clone(),
                permission_state: guard.permission_state,
                fallback_reason: guard.fallback_reason.clone(),
                dispatched_count: guard.records.len(),
                records: guard.records.clone(),
            }
        }
    }

    fn is_real_app_bundle(bundle_path: &str, bundle_identifier: Option<&str>) -> bool {
        if bundle_identifier.is_none_or(|id| id.trim().is_empty()) {
            return false;
        }
        let path = Path::new(bundle_path);
        path.extension().is_some_and(|ext| ext == "app")
            && path.join("Contents").join("Info.plist").is_file()
    }

    fn get_un_user_notification_center() -> Option<Retained<AnyObject>> {
        let cls = AnyClass::get(c"UNUserNotificationCenter")?;
        unsafe { msg_send![cls, currentNotificationCenter] }
    }

    fn get_legacy_ns_user_notification_center() -> Option<Retained<AnyObject>> {
        let cls = AnyClass::get(c"NSUserNotificationCenter")?;
        unsafe { msg_send![cls, defaultUserNotificationCenter] }
    }

    fn request_un_authorization(center: &AnyObject, state: Arc<Mutex<SharedNotificationState>>) {
        let options = UN_AUTH_OPTION_ALERT | UN_AUTH_OPTION_SOUND | UN_AUTH_OPTION_BADGE;
        let state_cb = Arc::clone(&state);
        let handler = RcBlock::new(move |granted: Bool, error: *mut NSError| {
            if let Ok(mut guard) = state_cb.lock() {
                if !error.is_null() {
                    let err_ref = unsafe { &*error };
                    let desc = err_ref.localizedDescription().to_string();
                    guard.fallback_reason = Some(format!(
                        "UNUserNotificationCenter autorização retornou erro: {desc}"
                    ));
                    if !granted.as_bool() {
                        guard.permission_state = NotificationPermissionState::Denied;
                    }
                } else if granted.as_bool() {
                    guard.permission_state = NotificationPermissionState::Authorized;
                } else {
                    guard.permission_state = NotificationPermissionState::Denied;
                }
            }
        });
        unsafe {
            let _: () = msg_send![
                center,
                requestAuthorizationWithOptions: options,
                completionHandler: &*handler
            ];
        }
    }

    fn refresh_un_settings(center: &AnyObject, state: Arc<Mutex<SharedNotificationState>>) {
        let state_cb = Arc::clone(&state);
        let handler = RcBlock::new(move |settings: *mut AnyObject| {
            if settings.is_null() {
                return;
            }
            let status_code: NSInteger = unsafe { msg_send![settings, authorizationStatus] };
            let mapped = match status_code {
                0 => NotificationPermissionState::NotDetermined,
                1 => NotificationPermissionState::Denied,
                2 | 4 => NotificationPermissionState::Authorized,
                3 => NotificationPermissionState::Provisional,
                _ => NotificationPermissionState::Unknown,
            };
            if let Ok(mut guard) = state_cb.lock() {
                guard.permission_state = mapped;
            }
        });
        unsafe {
            let _: () = msg_send![
                center,
                getNotificationSettingsWithCompletionHandler: &*handler
            ];
        }
    }

    fn post_un_notification(
        center: &AnyObject,
        notif_id: &str,
        request: &NotificationRequest,
        state: Arc<Mutex<SharedNotificationState>>,
    ) -> bool {
        let Some(content_cls) = AnyClass::get(c"UNMutableNotificationContent") else {
            return false;
        };
        let Some(req_cls) = AnyClass::get(c"UNNotificationRequest") else {
            return false;
        };

        let content: Option<Retained<AnyObject>> = unsafe { msg_send![content_cls, new] };
        let Some(content) = content else {
            return false;
        };

        let ns_title = NSString::from_str(&request.title);
        let ns_subtitle = NSString::from_str(&request.subtitle);
        let ns_body = NSString::from_str(&request.body);
        let ns_thread = NSString::from_str(&format!("idle-hub-account-{}", request.account_id));
        let ns_id = NSString::from_str(notif_id);

        unsafe {
            let _: () = msg_send![&*content, setTitle: &*ns_title];
            let _: () = msg_send![&*content, setSubtitle: &*ns_subtitle];
            let _: () = msg_send![&*content, setBody: &*ns_body];
            let _: () = msg_send![&*content, setThreadIdentifier: &*ns_thread];
            if let Some(sound_cls) = AnyClass::get(c"UNNotificationSound") {
                let sound: Option<Retained<AnyObject>> = msg_send![sound_cls, defaultSound];
                if let Some(sound) = sound {
                    let _: () = msg_send![&*content, setSound: &*sound];
                }
            }
        }

        let un_req: Option<Retained<AnyObject>> = unsafe {
            msg_send![
                req_cls,
                requestWithIdentifier: &*ns_id,
                content: &*content,
                trigger: Option::<&AnyObject>::None
            ]
        };
        let Some(un_req) = un_req else {
            return false;
        };

        let tracked_id = notif_id.to_string();
        let state_cb = Arc::clone(&state);
        let handler = RcBlock::new(move |error: *mut NSError| {
            if let Ok(mut guard) = state_cb.lock() {
                if let Some(rec) = guard.records.iter_mut().find(|r| r.id == tracked_id) {
                    if !error.is_null() {
                        let err_ref = unsafe { &*error };
                        let desc = err_ref.localizedDescription().to_string();
                        rec.delivery_status = "error".to_string();
                        rec.fallback_reason = Some(desc);
                    } else {
                        rec.delivery_status = "delivered".to_string();
                    }
                }
            }
        });

        unsafe {
            let _: () = msg_send![
                center,
                addNotificationRequest: &*un_req,
                withCompletionHandler: &*handler
            ];
        }
        true
    }

    fn post_legacy_ns_notification(request: &NotificationRequest) -> bool {
        let Some(center) = get_legacy_ns_user_notification_center() else {
            return false;
        };
        let Some(notif_cls) = AnyClass::get(c"NSUserNotification") else {
            return false;
        };
        let notif: Option<Retained<AnyObject>> = unsafe { msg_send![notif_cls, new] };
        let Some(notif) = notif else {
            return false;
        };
        let ns_title = NSString::from_str(&request.title);
        let ns_subtitle = NSString::from_str(&request.subtitle);
        let ns_body = NSString::from_str(&request.body);
        unsafe {
            let _: () = msg_send![&*notif, setTitle: &*ns_title];
            let _: () = msg_send![&*notif, setSubtitle: &*ns_subtitle];
            let _: () = msg_send![&*notif, setInformativeText: &*ns_body];
            let _: () = msg_send![&*center, deliverNotification: &*notif];
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_sink_captures_exhausted_and_login_required_notifications() {
        let mut sink = RecordingNotificationSink::new();
        let acc_id = Uuid::new_v4();
        let store_id = Uuid::new_v4();

        let rec1 = sink.dispatch(&NotificationRequest {
            account_id: acc_id,
            game_name: "Evolve Idle".into(),
            account_name: "Conta 1".into(),
            data_store_uuid: store_id,
            kind: NotificationKind::ReconnectExhausted,
            title: "Idle Hub — Atenção necessária".into(),
            subtitle: "Evolve Idle · Conta 1".into(),
            body: "Tentativas automáticas esgotadas (3/3).".into(),
            created_at: 1_700_000_000,
        });
        assert_eq!(rec1.kind, NotificationKind::ReconnectExhausted);
        assert_eq!(rec1.delivery_status, "delivered");

        let rec2 = sink.dispatch(&NotificationRequest {
            account_id: acc_id,
            game_name: "Evolve Idle".into(),
            account_name: "Conta 1".into(),
            data_store_uuid: store_id,
            kind: NotificationKind::LoginRequired,
            title: "Idle Hub — Login necessário".into(),
            subtitle: "Evolve Idle · Conta 1".into(),
            body: "É preciso entrar novamente nesta conta.".into(),
            created_at: 1_700_000_010,
        });
        assert_eq!(rec2.kind, NotificationKind::LoginRequired);

        let status = sink.status();
        assert_eq!(status.dispatched_count, 2);
        assert_eq!(status.records.len(), 2);
        assert_eq!(status.backend, NotificationBackend::Mock);
    }
}

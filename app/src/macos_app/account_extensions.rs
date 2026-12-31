//! Extensões por conta com o suporte nativo do WebKit (`WKWebExtension`, macOS 15.4+).

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2::{sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSMenu, NSMenuItem, NSModalResponseOK, NSOpenPanel};
use objc2_foundation::{ns_string, NSError, NSString, NSURLRequest, NSURL};
use objc2_web_kit::{
    WKWebExtension, WKWebExtensionContext, WKWebExtensionContextPermissionStatus,
    WKWebExtensionController, WKWebExtensionControllerConfiguration, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore,
};
use uuid::Uuid;

use super::{nsuuid_from_uuid, AppDelegate};
use crate::account_extensions::{AccountExtensions, ApprovedExtension, ExtensionAccess};
use crate::model::AccountProfile;

/// Fator do `tag` do menu: `índice da conta * 16 + índice da extensão`.
const MENU_TAG_STRIDE: isize = 16;

fn extensions_supported() -> bool {
    AnyClass::get(c"WKWebExtensionController").is_some()
}

fn requested_access(extension: &WKWebExtension) -> ExtensionAccess {
    unsafe {
        ExtensionAccess {
            permissions: extension
                .requestedPermissions()
                .iter()
                .map(|p| p.to_string())
                .collect(),
            hosts: extension
                .allRequestedMatchPatterns()
                .iter()
                .map(|p| p.string().to_string())
                .collect(),
        }
    }
}

/// Lê a pasta da extensão; o resultado chega na thread principal.
fn read_extension(
    mtm: MainThreadMarker,
    path: &std::path::Path,
    done: impl Fn(Result<Retained<WKWebExtension>, String>) + 'static,
) {
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let block = RcBlock::new(move |extension: *mut WKWebExtension, error: *mut NSError| {
        // SAFETY: o WebKit entrega ponteiros nulos ou objetos vivos durante a chamada.
        let result = match unsafe { Retained::retain(extension) } {
            Some(extension) => Ok(extension),
            None => Err(unsafe { error.as_ref() }
                .map(|err| err.localizedDescription().to_string())
                .unwrap_or_else(|| "manifest.json inválido ou ausente".to_string())),
        };
        done(result);
    });
    unsafe { WKWebExtension::extensionWithResourceBaseURL_completionHandler(&url, &block, mtm) };
}

/// Carrega no controlador da conta concedendo só o que foi aprovado.
fn load_approved(
    controller: &WKWebExtensionController,
    extension: &WKWebExtension,
    approved: &ApprovedExtension,
) -> Result<(), String> {
    if !approved.access.covers(&requested_access(extension)) {
        return Err("passou a pedir novas permissões; adicione a pasta de novo".to_string());
    }
    let granted = WKWebExtensionContextPermissionStatus::GrantedExplicitly;
    unsafe {
        let context = WKWebExtensionContext::contextForExtension(extension);
        context.setUniqueIdentifier(&NSString::from_str(&approved.id.to_string()));
        for permission in extension.requestedPermissions().iter() {
            context.setPermissionStatus_forPermission(granted, &permission);
        }
        for pattern in extension.allRequestedMatchPatterns().iter() {
            context.setPermissionStatus_forMatchPattern(granted, &pattern);
        }
        controller
            .loadExtensionContext_error(&context)
            .map_err(|err| err.localizedDescription().to_string())
    }
}

impl AppDelegate {
    fn account_extensions(&self) -> Result<AccountExtensions, String> {
        let guard = self.ivars().context.borrow();
        let ctx = guard.as_ref().ok_or("Idle Hub ainda iniciando.")?;
        match ctx.hub.storage().load_account_extensions_json() {
            Ok(Some(raw)) => serde_json::from_str(&raw).map_err(|err| err.to_string()),
            Ok(None) => Ok(AccountExtensions::default()),
            Err(err) => Err(err.to_string()),
        }
    }

    /// Lê, altera e grava; uma lista ilegível nunca é sobrescrita.
    fn update_account_extensions(
        &self,
        change: impl FnOnce(&mut AccountExtensions) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut all = self.account_extensions()?;
        change(&mut all)?;
        let raw = serde_json::to_string(&all).map_err(|err| err.to_string())?;
        let mut guard = self.ivars().context.borrow_mut();
        let ctx = guard.as_mut().ok_or("Idle Hub ainda iniciando.")?;
        ctx.hub
            .storage_mut()
            .save_account_extensions_json(&raw)
            .map_err(|err| err.to_string())
    }

    fn show_extension_notice(&self, message: String) {
        *self.ivars().sidebar_notice.borrow_mut() = Some(message);
        self.rebuild_sidebar();
    }

    /// Controlador próprio da conta, ou `None` se ela não usa extensões.
    pub(super) fn attach_account_extensions(
        &self,
        mtm: MainThreadMarker,
        account: &AccountProfile,
        config: &WKWebViewConfiguration,
        data_store: &WKWebsiteDataStore,
    ) -> Option<Retained<WKWebExtensionController>> {
        let has_extensions = self
            .account_extensions()
            .is_ok_and(|all| !all.for_account(account.id).is_empty());
        if !has_extensions || !extensions_supported() {
            return None;
        }
        unsafe {
            let controller_config =
                WKWebExtensionControllerConfiguration::configurationWithIdentifier(
                    &nsuuid_from_uuid(account.data_store_uuid),
                    mtm,
                );
            controller_config.setDefaultWebsiteDataStore(Some(data_store));
            let controller = WKWebExtensionController::initWithConfiguration(
                WKWebExtensionController::alloc(mtm),
                &controller_config,
            );
            config.setWebExtensionController(Some(&controller));
            Some(controller)
        }
    }

    /// Abre o jogo depois que todas as extensões da conta carregaram ou falharam: scripts
    /// de `document_start` só valem para páginas abertas depois do carregamento.
    pub(super) fn load_game_after_extensions(
        &self,
        mtm: MainThreadMarker,
        account_id: Uuid,
        controller: Retained<WKWebExtensionController>,
        webview: Retained<WKWebView>,
        request: Retained<NSURLRequest>,
    ) {
        let approved = self
            .account_extensions()
            .map(|all| all.for_account(account_id).to_vec())
            .unwrap_or_default();
        if approved.is_empty() {
            let _ = unsafe { webview.loadRequest(&request) };
            return;
        }
        let pending = Rc::new(Cell::new(approved.len()));
        for item in approved {
            let path = item.path.clone();
            let (pending, controller) = (pending.clone(), controller.clone());
            let (webview, request) = (webview.clone(), request.clone());
            let this = self.retain_delegate();
            read_extension(mtm, &path, move |result| {
                let loaded = result.and_then(|ext| load_approved(&controller, &ext, &item));
                if let Err(err) = loaded {
                    this.show_extension_notice(format!(
                        "Extensão “{}” não carregou: {err}.",
                        item.name
                    ));
                }
                pending.set(pending.get() - 1);
                // A aba pode ter sido fechada ou recriada durante a leitura.
                let is_current = this
                    .ivars()
                    .webviews
                    .borrow()
                    .get(&account_id)
                    .is_some_and(|active| std::ptr::eq(&*active.webview, &*webview));
                if pending.get() == 0 && is_current {
                    let _ = unsafe { webview.loadRequest(&request) };
                }
            });
        }
    }

    pub(super) fn extensions_submenu(
        &self,
        mtm: MainThreadMarker,
        account_id: Uuid,
        acc_idx: isize,
    ) -> Retained<NSMenuItem> {
        let root = NSMenuItem::new(mtm);
        root.setTitle(ns_string!("Extensões"));
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Extensões"));
        let add = |title: &str, action, tag| {
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(title),
                    action,
                    ns_string!(""),
                )
            };
            item.setTag(tag);
            unsafe { item.setTarget(Some(self)) };
            menu.addItem(&item);
        };
        if !extensions_supported() {
            add("Requer macOS 15.4 ou mais novo", None, 0);
        } else {
            let all = self.account_extensions().unwrap_or_default();
            for (idx, ext) in all.for_account(account_id).iter().enumerate() {
                add(
                    &format!("Remover “{}”…", ext.name),
                    Some(sel!(removeAccountExtensionFromSidebar:)),
                    acc_idx * MENU_TAG_STRIDE + idx as isize,
                );
            }
            add(
                "Adicionar pasta de extensão…",
                Some(sel!(addAccountExtensionFromSidebar:)),
                acc_idx,
            );
        }
        root.setSubmenu(Some(&menu));
        root
    }

    pub(super) fn pick_account_extension(&self, account_id: Uuid) {
        let mtm = MainThreadMarker::from(self);
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseFiles(false);
        panel.setCanChooseDirectories(true);
        panel.setAllowsMultipleSelection(false);
        panel.setMessage(Some(ns_string!(
            "Escolha a pasta descompactada que contém o manifest.json"
        )));
        if panel.runModal() != NSModalResponseOK {
            return;
        }
        let Some(path) = panel
            .URL()
            .and_then(|url| url.path())
            .map(|p| PathBuf::from(p.to_string()))
        else {
            return;
        };
        let this = self.retain_delegate();
        let folder = path.clone();
        read_extension(mtm, &path, move |result| match result {
            Ok(extension) => this.confirm_account_extension(account_id, &folder, &extension),
            Err(err) => this.show_extension_notice(format!("Extensão não reconhecida: {err}.")),
        });
    }

    fn confirm_account_extension(
        &self,
        account_id: Uuid,
        path: &std::path::Path,
        extension: &WKWebExtension,
    ) {
        let name = unsafe { extension.displayName() }
            .map(|n| n.to_string())
            .unwrap_or_else(|| "Sem nome".to_string());
        let access = requested_access(extension);
        let account = self
            .account_display_name(account_id)
            .unwrap_or_else(|| "esta conta".to_string());
        if !self.confirm_destructive(
            &format!("Adicionar “{name}” à conta “{account}”?"),
            &format!(
                "{}\n\nEla poderá ler e agir nesses sites com a sua conta conectada. Só adicione extensões em que você confia. O jogo desta conta será recarregado.",
                access.describe()
            ),
            "Adicionar",
        ) {
            return;
        }
        let result = self
            .update_account_extensions(|all| all.approve(account_id, name, path.into(), access));
        self.finish_extension_change(account_id, result);
    }

    pub(super) fn remove_account_extension_by_tag(&self, tag: isize) {
        let (Ok(acc_idx), Ok(ext_idx)) = (
            usize::try_from(tag / MENU_TAG_STRIDE),
            usize::try_from(tag % MENU_TAG_STRIDE),
        ) else {
            return;
        };
        let account_id = self
            .ivars()
            .sidebar_account_ids
            .borrow()
            .get(acc_idx)
            .copied();
        let Some(account_id) = account_id else {
            return;
        };
        let extension = self
            .account_extensions()
            .ok()
            .and_then(|all| all.for_account(account_id).get(ext_idx).cloned());
        let Some(extension) = extension else {
            return;
        };
        if !self.confirm_destructive(
            &format!("Remover “{}” desta conta?", extension.name),
            "A pasta da extensão continua no seu Mac. O jogo desta conta será recarregado.",
            "Remover",
        ) {
            return;
        }
        let result = self.update_account_extensions(|all| {
            all.remove(account_id, extension.id);
            Ok(())
        });
        self.finish_extension_change(account_id, result);
    }

    fn finish_extension_change(&self, account_id: Uuid, result: Result<(), String>) {
        if let Err(err) = result {
            self.show_extension_notice(err);
            return;
        }
        *self.ivars().sidebar_notice.borrow_mut() = None;
        if self.ivars().webviews.borrow().contains_key(&account_id) {
            self.reopen_webview_cleanly(account_id);
        }
        self.rebuild_sidebar();
    }

    pub(super) fn forget_account_extensions(&self, account_id: Uuid) {
        let _ = self.update_account_extensions(|all| {
            all.forget_account(account_id);
            Ok(())
        });
    }

    fn retain_delegate(&self) -> Retained<Self> {
        // SAFETY: `self` é um objeto Objective-C vivo.
        unsafe { Retained::retain(self as *const Self as *mut Self) }.expect("delegate vivo")
    }
}

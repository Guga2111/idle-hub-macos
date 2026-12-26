//! Fila de lives na Central pokeAFK: consulta de quem está ao vivo, avisos e abertura no painel.

use std::collections::HashMap;
use std::thread;

use objc2::DefinedClass;
use objc2_foundation::NSString;
use serde_json::{json, Value};

use super::{unix_now, wake_main_thread, AppDelegate, LinkUiEvent, PanelPage};
use crate::live_channel::parse_live_channel_link;
use crate::live_queue::{
    live_preview_url, preview_means_live, LiveQueue, LIVE_REWARDS, LIVE_STATUS_INTERVAL_SECS,
};
use crate::notifications::{NotificationKind, NotificationRequest, NotificationSink};

#[derive(Default)]
pub(super) struct LiveQueueRuntime {
    /// Última resposta por canal; canal ausente ainda não foi consultado.
    online: HashMap<String, bool>,
    checked_at: i64,
    checking: bool,
    failed: bool,
}

impl AppDelegate {
    pub(super) fn live_queue(&self) -> LiveQueue {
        let guard = self.ivars().context.borrow();
        guard
            .as_ref()
            .and_then(|ctx| ctx.hub.storage().load_live_queue_json().ok().flatten())
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    fn save_live_queue(&self, queue: &LiveQueue) -> Result<(), String> {
        let raw = serde_json::to_string(queue).map_err(|err| err.to_string())?;
        let mut guard = self.ivars().context.borrow_mut();
        let ctx = guard.as_mut().ok_or("Idle Hub ainda iniciando.")?;
        ctx.hub
            .storage_mut()
            .save_live_queue_json(&raw)
            .map_err(|err| err.to_string())
    }

    pub(super) fn live_queue_ui_json(&self) -> Value {
        let queue = self.live_queue();
        let rt = self.ivars().live_queue_runtime.borrow();
        let channels: Vec<Value> = queue
            .channels
            .iter()
            .map(|c| json!({ "name": c, "online": rt.online.get(c) }))
            .collect();
        json!({
            "channels": channels,
            "light_mode": queue.light_mode,
            "notify_live": queue.notify_live,
            "rewards": LIVE_REWARDS,
            "checked_at": rt.checked_at,
            "checking": rt.checking,
            "failed": rt.failed,
        })
    }

    /// Ações da aba Lives. Erro volta como texto para o aviso na tela.
    pub(super) fn handle_live_queue_action(
        &self,
        action: &str,
        payload: &Value,
    ) -> Result<(), String> {
        let channel = payload.get("channel").and_then(Value::as_str).unwrap_or("");
        let enabled = payload.get("enabled").and_then(Value::as_bool);
        let mut queue = self.live_queue();
        match action {
            "live_add" => {
                queue.add(channel)?;
            }
            "live_remove" => queue.remove(channel),
            "live_move" => queue.shift(channel, payload["up"].as_bool().unwrap_or(false)),
            "live_light_mode" => queue.light_mode = enabled.unwrap_or(queue.light_mode),
            "live_notify" => queue.notify_live = enabled.unwrap_or(queue.notify_live),
            "live_refresh" => {
                self.refresh_live_status(true);
                return Ok(());
            }
            "live_open" => return self.open_queued_live(&queue, channel),
            _ => return Ok(()),
        }
        self.save_live_queue(&queue)?;
        if action == "live_add" {
            self.refresh_live_status(true);
        }
        Ok(())
    }

    /// Abre a página oficial do canal, com chat e loja de pontos, no painel lateral.
    fn open_queued_live(&self, queue: &LiveQueue, channel: &str) -> Result<(), String> {
        if !queue.channels.iter().any(|c| c == channel) {
            return Err("Canal fora da fila.".to_string());
        }
        let live = parse_live_channel_link(&format!("https://www.twitch.tv/{channel}"))
            .map_err(|err| err.to_string())?;
        self.close_pokeafk_hub();
        self.open_live_panel();
        if let Some(controls) = self.ivars().live_panel_controls.get() {
            controls
                .url_field
                .setStringValue(&NSString::from_str(&live.page_url()));
        }
        self.start_panel_webview(PanelPage::LivePage(live));
        Ok(())
    }

    /// Consulta quem está ao vivo, fora da thread principal. Sem `force`, respeita o intervalo e
    /// só roda com a Central aberta ou os avisos ligados.
    pub(super) fn refresh_live_status(&self, force: bool) {
        let queue = self.live_queue();
        if queue.channels.is_empty() || !self.activation_allows_games() {
            return;
        }
        let now = unix_now();
        {
            let mut rt = self.ivars().live_queue_runtime.borrow_mut();
            let due = now - rt.checked_at >= LIVE_STATUS_INTERVAL_SECS
                && (queue.notify_live || self.is_pokeafk_hub_open());
            if rt.checking || !(force || due) {
                return;
            }
            rt.checking = true;
        }
        let tx = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                self.ivars().live_queue_runtime.borrow_mut().checking = false;
                return;
            };
            ctx.link_event_tx.clone()
        };
        thread::spawn(move || {
            let results = queue
                .channels
                .into_iter()
                .map(|c| {
                    let online =
                        http::final_url(&live_preview_url(&c)).map(|url| preview_means_live(&url));
                    (c, online)
                })
                .collect();
            let _ = tx.send(LinkUiEvent::LiveStatusChecked { results });
            wake_main_thread();
        });
    }

    pub(super) fn handle_live_status(&self, results: Vec<(String, Option<bool>)>) {
        let now = unix_now();
        let mut went_live = Vec::new();
        {
            let mut rt = self.ivars().live_queue_runtime.borrow_mut();
            rt.checking = false;
            rt.checked_at = now;
            rt.failed = results.iter().any(|(_, online)| online.is_none());
            for (channel, online) in results {
                // Sem resposta, vale a última conhecida.
                let Some(online) = online else { continue };
                if rt.online.insert(channel.clone(), online) == Some(false) && online {
                    went_live.push(channel);
                }
            }
        }
        let queue = self.live_queue();
        if queue.notify_live {
            for channel in went_live.iter().filter(|c| queue.channels.contains(c)) {
                let request = NotificationRequest {
                    account_id: None,
                    game_name: "pokeAFK".to_string(),
                    account_name: channel.clone(),
                    data_store_uuid: None,
                    kind: NotificationKind::LiveOnline,
                    sound_kind: NotificationKind::LiveOnline.default_sound(),
                    title: format!("{channel} está ao vivo"),
                    subtitle: "Lives · pokeAFK".to_string(),
                    body: "Abra a aba Lives da Central pokeAFK para assistir e juntar pontos."
                        .to_string(),
                    created_at: now,
                };
                if let Some(notifier) = self.ivars().notifier.borrow_mut().as_mut() {
                    let _ = notifier.dispatch(&request);
                }
            }
        }
        if self.is_pokeafk_hub_open() {
            self.push_pokeafk_ui_state();
        }
    }
}

mod http {
    use std::sync::mpsc;
    use std::time::Duration;

    use block2::RcBlock;
    use objc2_foundation::{
        NSData, NSError, NSString, NSURLRequest, NSURLResponse, NSURLSession,
        NSURLSessionConfiguration, NSURL,
    };

    const TIMEOUT_SECS: f64 = 8.0;

    /// URL a que `url` chega depois dos redirecionamentos (`None` sem resposta). Sem cookies nem
    /// cache.
    pub(super) fn final_url(url: &str) -> Option<String> {
        let request =
            NSURLRequest::requestWithURL(&*NSURL::URLWithString(&NSString::from_str(url))?);
        let cfg = NSURLSessionConfiguration::ephemeralSessionConfiguration();
        cfg.setTimeoutIntervalForResource(TIMEOUT_SECS);
        let session = NSURLSession::sessionWithConfiguration(&cfg);
        let (tx, rx) = mpsc::channel();
        let handler = RcBlock::new(
            move |_data: *mut NSData, response: *mut NSURLResponse, _error: *mut NSError| {
                let url = unsafe { response.as_ref() }
                    .and_then(|r| r.URL())
                    .and_then(|u| u.absoluteString())
                    .map(|s| s.to_string());
                let _ = tx.send(url);
            },
        );
        let task = unsafe { session.dataTaskWithRequest_completionHandler(&request, &handler) };
        task.resume();
        let result = rx.recv_timeout(Duration::from_secs_f64(TIMEOUT_SECS + 2.0));
        session.finishTasksAndInvalidate();
        result.ok().flatten()
    }
}

//! Leitura de memória por aba na interface (#279; especificação #273 § 8.7).
//!
//! A associação aba → processo vem da própria `WKWebView` (`_webProcessIdentifier`, e
//! `_networkProcessIdentifier`/`_gpuProcessIdentifier` para os serviços comuns). São SPIs do
//! WebKit: cada uma é consultada com `respondsToSelector:` e, sem ela, a leitura fica
//! indisponível em vez de adivinhada. A medição e a atribuição ficam em [`crate::memory`].
//!
//! A amostra roda no laço principal: lê os PIDs das WebViews (que só podem ser tocadas aqui)
//! e faz uma chamada `proc_pid_rusage` por processo distinto, sem recarregar nada. Ela só se
//! repete enquanto alguma leitura está à vista ([`crate::memory::readings_in_view`]); fora
//! disso o temporizador é invalidado, e volta com uma amostra imediata ao reaparecer.

use std::ptr::NonNull;
use std::time::Instant;

use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::{sel, DefinedClass};
use objc2_app_kit::NSWindowOcclusionState;
use objc2_foundation::NSTimer;
use objc2_web_kit::WKWebView;
use serde_json::{json, Value};
use uuid::Uuid;

use super::{unix_now, AppDelegate, MainOverlay, ACTIVE_DELEGATE};
use crate::config::WindowState;
use crate::memory::{
    self, app_summary, attribute, readings_in_view, AppMemory, MemorySnapshot, ProcessLookup,
    SampleInput, TabMemory, SAMPLE_INTERVAL_SECS, SAMPLE_TOLERANCE_SECS,
};

/// Processo auxiliar do WebKit ligado a uma `WKWebView`.
#[derive(Debug, Clone, Copy)]
pub(super) enum WebKitProcess {
    WebContent,
    Networking,
    Gpu,
}

/// PID que a WebView informa para o processo pedido.
pub(super) fn webkit_process(webview: &WKWebView, process: WebKitProcess) -> ProcessLookup {
    let selector = match process {
        WebKitProcess::WebContent => sel!(_webProcessIdentifier),
        WebKitProcess::Networking => sel!(_networkProcessIdentifier),
        WebKitProcess::Gpu => sel!(_gpuProcessIdentifier),
    };
    let responds: bool = unsafe { msg_send![webview, respondsToSelector: selector] };
    if !responds {
        return ProcessLookup::Unsupported;
    }
    let pid: i32 = unsafe {
        match process {
            WebKitProcess::WebContent => msg_send![webview, _webProcessIdentifier],
            WebKitProcess::Networking => msg_send![webview, _networkProcessIdentifier],
            WebKitProcess::Gpu => msg_send![webview, _gpuProcessIdentifier],
        }
    };
    ProcessLookup::from_raw_pid(true, pid)
}

/// Estado da amostragem e última leitura.
#[derive(Default)]
pub(super) struct MemoryUiState {
    snapshot: MemorySnapshot,
    /// Temporizador periódico; `None` com as leituras fora de vista.
    timer: Option<Retained<NSTimer>>,
    /// Amostra imediata já agendada.
    kick: Option<Retained<NSTimer>>,
    /// As abas mudaram (aberta, fechada, processo trocado) desde a última amostra.
    dirty: bool,
    in_view: bool,
    samples: u64,
    starts: u64,
    stops: u64,
    last_sample_micros: u64,
    max_sample_micros: u64,
    total_sample_micros: u64,
    last_apply_micros: u64,
    last_sample_at: Option<i64>,
}

fn schedule(interval: f64, repeats: bool, fire: fn(&AppDelegate)) -> Retained<NSTimer> {
    let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
        ACTIVE_DELEGATE.with(|slot| {
            if let Some(delegate) = slot.borrow().as_ref() {
                fire(delegate);
            }
        });
    });
    let timer =
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(interval, repeats, &block) };
    timer.setTolerance(if repeats { SAMPLE_TOLERANCE_SECS } else { 0.0 });
    timer
}

impl AppDelegate {
    /// Leitura atual de uma aba ativa (`None` antes da primeira amostra).
    pub(super) fn tab_memory(&self, account_id: Uuid) -> Option<TabMemory> {
        self.ivars()
            .memory
            .borrow()
            .snapshot
            .tabs
            .get(&account_id)
            .copied()
    }

    /// Memória medida do app na última amostra (`None` antes da primeira).
    pub(super) fn app_memory(&self) -> Option<AppMemory> {
        let state = self.ivars().memory.borrow();
        (state.samples > 0).then_some(state.snapshot.app)
    }

    pub(super) fn app_memory_summary(&self) -> Option<String> {
        self.app_memory().map(|app| app_summary(&app))
    }

    fn memory_readings_in_view(&self) -> bool {
        if self.ivars().is_terminating.get() {
            return false;
        }
        // Com `--no-activate-for-testing`, a janela da suíte pode ficar atrás das janelas de quem
        // usa o Mac; só a cobertura deixa de contar (oculta e minimizada continuam pausando).
        let ignore_occlusion = self.no_activate_for_testing();
        let window_on_screen = self.ivars().window_state.get() == WindowState::Visible
            && self.ivars().window.get().is_some_and(|w| {
                w.isVisible()
                    && !w.isMiniaturized()
                    && (ignore_occlusion
                        || w.occlusionState().contains(NSWindowOcclusionState::Visible))
            });
        let game_area_shown =
            self.ivars().overlay.get() == MainOverlay::None && self.activation_allows_games();
        readings_in_view(
            window_on_screen,
            self.ivars().webviews.borrow().len(),
            self.sidebar_state().mode,
            self.ivars().view_mode.get(),
            game_area_shown,
        )
    }

    /// As abas mudaram: a leitura de uma aba fechada sai na hora, e a próxima amostra vem já.
    pub(super) fn mark_memory_dirty(&self, closed: Option<Uuid>) {
        {
            let mut state = self.ivars().memory.borrow_mut();
            if let Some(id) = closed {
                state.snapshot.tabs.remove(&id);
            }
            state.dirty = true;
        }
        self.sync_memory_sampling();
    }

    /// Liga ou desliga a amostragem conforme a visibilidade das leituras. Nunca amostra aqui
    /// dentro: a amostra imediata vai para a próxima volta do laço, fora de qualquer layout.
    pub(super) fn sync_memory_sampling(&self) {
        let in_view = self.memory_readings_in_view();
        let mut state = self.ivars().memory.borrow_mut();
        state.in_view = in_view;
        if !in_view {
            if let Some(timer) = state.timer.take() {
                timer.invalidate();
                state.stops += 1;
            }
            if let Some(kick) = state.kick.take() {
                kick.invalidate();
            }
            return;
        }
        if (state.timer.is_none() || state.dirty) && state.kick.is_none() {
            state.kick = Some(schedule(0.0, false, |delegate| {
                delegate.ivars().memory.borrow_mut().kick = None;
                delegate.memory_tick();
            }));
        }
    }

    pub(super) fn stop_memory_sampling(&self) {
        let mut state = self.ivars().memory.borrow_mut();
        for timer in [state.timer.take(), state.kick.take()]
            .into_iter()
            .flatten()
        {
            timer.invalidate();
        }
        state.in_view = false;
    }

    fn memory_tick(&self) {
        if !self.memory_readings_in_view() {
            self.sync_memory_sampling();
            return;
        }
        self.sample_memory();
        let mut state = self.ivars().memory.borrow_mut();
        if state.timer.is_none() {
            state.timer = Some(schedule(SAMPLE_INTERVAL_SECS, true, |delegate| {
                delegate.memory_tick()
            }));
            state.starts += 1;
        }
    }

    /// Lê os processos das WebViews, mede e atualiza as leituras à vista.
    fn sample_memory(&self) {
        let started = Instant::now();
        let mut input = SampleInput {
            app_pid: std::process::id() as i32,
            ..SampleInput::default()
        };
        let mut services: Vec<i32> = Vec::new();
        let mut add_services = |webview: &WKWebView| {
            for process in [WebKitProcess::Networking, WebKitProcess::Gpu] {
                if let ProcessLookup::Pid(pid) = webkit_process(webview, process) {
                    if !services.contains(&pid) {
                        services.push(pid);
                    }
                }
            }
        };
        for (id, entry) in self.ivars().webviews.borrow().iter() {
            input.tabs.push((
                *id,
                webkit_process(&entry.webview, WebKitProcess::WebContent),
            ));
            add_services(&entry.webview);
        }
        if let Some(live) = self.ivars().panel_session.borrow().as_ref() {
            input.live_panel = Some(webkit_process(&live.webview, WebKitProcess::WebContent));
            add_services(&live.webview);
        }
        input.shared_services = services;
        let snapshot = attribute(&input, memory::phys_footprint);
        let micros = started.elapsed().as_micros() as u64;
        {
            let mut state = self.ivars().memory.borrow_mut();
            state.snapshot = snapshot;
            state.dirty = false;
            state.samples += 1;
            state.last_sample_micros = micros;
            state.max_sample_micros = state.max_sample_micros.max(micros);
            state.total_sample_micros += micros;
            state.last_sample_at = Some(unix_now());
        }
        let applied = Instant::now();
        self.refresh_sidebar_memory();
        self.refresh_grid_memory();
        self.ivars().memory.borrow_mut().last_apply_micros = applied.elapsed().as_micros() as u64;
    }

    /// Leituras, total do app e custo da amostragem para o socket de controle.
    pub(super) fn memory_status_json(&self) -> Value {
        let state = self.ivars().memory.borrow();
        let tabs: serde_json::Map<String, Value> = self
            .ivars()
            .webviews
            .borrow()
            .keys()
            .map(|id| {
                (
                    id.to_string(),
                    memory::reading_json(state.snapshot.tabs.get(id)),
                )
            })
            .collect();
        json!({
            "sampling": {
                "running": state.timer.is_some(),
                "in_view": state.in_view,
                "interval_secs": SAMPLE_INTERVAL_SECS,
                "tolerance_secs": SAMPLE_TOLERANCE_SECS,
                "samples": state.samples,
                "starts": state.starts,
                "stops": state.stops,
                "last_sample_at": state.last_sample_at,
                "last_sample_micros": state.last_sample_micros,
                "max_sample_micros": state.max_sample_micros,
                "mean_sample_micros": state.total_sample_micros.checked_div(state.samples),
                "last_apply_micros": state.last_apply_micros,
                "processes_measured": state.snapshot.processes_measured,
            },
            "tabs": tabs,
            "app": state.snapshot.app,
            "app_summary": (state.samples > 0).then(|| app_summary(&state.snapshot.app)),
        })
    }
}

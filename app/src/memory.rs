//! Leitura de memória por aba de jogo (#279).
//!
//! **Fonte do valor:** a memória física (`ri_phys_footprint`) do processo
//! `com.apple.WebKit.WebContent` que renderiza a aba, lida com `proc_pid_rusage` — a mesma
//! grandeza da coluna “Memória” do Monitor de Atividade e da coluna `MEM` do `top`. O app
//! associa a aba ao processo pelo PID que a própria `WKWebView` informa; essa associação fica
//! na camada AppKit e chega aqui como [`ProcessLookup`].
//!
//! **Atribuição:** um processo usado por uma única aba é dela ([`TabMemory::Exclusive`]). Um
//! processo usado por mais de uma aba (ou pela aba e pelo painel de lives) é **compartilhado**:
//! cada aba mostra o valor do processo inteiro, marcado como tal ([`TabMemory::Shared`]), e o
//! total do app conta o processo uma vez. Os serviços comuns a todas as abas (`Networking` e
//! `GPU`) nunca entram na leitura de uma aba, só no total do app ([`AppMemory`]).
//!
//! O total é a soma dos processos **medidos**, não do app inteiro: aba ou serviço cujo PID o
//! WebKit não informa não aparece nele, e o resumo diz o que ficou de fora.
//!
//! **Falhas:** sem associação (WebKit sem a informação, aba sem processo depois de um
//! encerramento) ou sem medição (o sistema recusou), a leitura é [`TabMemory::Unavailable`] e a
//! interface mostra “RAM —”. Nada aqui exige privilégio: o processo é do mesmo usuário.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::model::{SidebarMode, ViewMode};

/// Intervalo entre amostras enquanto alguma leitura está à vista.
pub const SAMPLE_INTERVAL_SECS: f64 = 5.0;
/// Folga dada ao sistema para agrupar o disparo do temporizador com outros.
pub const SAMPLE_TOLERANCE_SECS: f64 = 1.0;

const MIB: f64 = 1024.0 * 1024.0;

/// O que a `WKWebView` informou sobre o processo dela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessLookup {
    Pid(i32),
    /// A WebView não tem processo agora (encerrado ou ainda não criado).
    NoProcess,
    /// Esta versão do WebKit não informa o processo.
    Unsupported,
}

impl ProcessLookup {
    pub fn from_raw_pid(responds: bool, pid: i32) -> Self {
        match (responds, pid) {
            (false, _) => Self::Unsupported,
            (true, pid) if pid > 0 => Self::Pid(pid),
            (true, _) => Self::NoProcess,
        }
    }

    fn pid(self) -> Option<i32> {
        match self {
            Self::Pid(pid) => Some(pid),
            _ => None,
        }
    }
}

/// Processos lidos no momento da amostra.
#[derive(Debug, Clone, Default)]
pub struct SampleInput {
    pub app_pid: i32,
    /// WebContent de cada aba de jogo ativa.
    pub tabs: Vec<(Uuid, ProcessLookup)>,
    /// WebContent do painel de lives, se carregado.
    pub live_panel: Option<ProcessLookup>,
    /// Serviços do WebKit comuns a todas as abas (rede e GPU), já sem repetição.
    pub shared_services: Vec<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableReason {
    /// O WebKit desta versão do macOS não informa o processo da aba.
    Unsupported,
    /// A aba está sem processo (encerrado, ou recarregando depois de uma falha).
    NoProcess,
    /// O sistema não devolveu a medição do processo.
    MeasureFailed,
}

impl UnavailableReason {
    fn describe(self) -> &'static str {
        match self {
            Self::Unsupported => "o WebKit desta versão do macOS não informa o processo da aba",
            Self::NoProcess => "a aba está sem processo agora",
            Self::MeasureFailed => "o macOS não devolveu a medição do processo",
        }
    }
}

/// Leitura de uma aba.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TabMemory {
    Exclusive {
        pid: i32,
        bytes: u64,
    },
    /// O processo também atende `others` abas ou painéis; `bytes` é do processo inteiro.
    Shared {
        pid: i32,
        bytes: u64,
        others: usize,
    },
    Unavailable {
        reason: UnavailableReason,
    },
}

impl TabMemory {
    pub fn bytes(&self) -> Option<u64> {
        match self {
            Self::Exclusive { bytes, .. } | Self::Shared { bytes, .. } => Some(*bytes),
            Self::Unavailable { .. } => None,
        }
    }

    pub fn pid(&self) -> Option<i32> {
        match self {
            Self::Exclusive { pid, .. } | Self::Shared { pid, .. } => Some(*pid),
            Self::Unavailable { .. } => None,
        }
    }
}

/// Memória medida do app: soma dos processos com PID conhecido e medição, cada um uma vez.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct AppMemory {
    /// Processo do Idle Hub (interface, hub e SQLite).
    pub app_bytes: u64,
    /// WebContent das abas de jogo, um por processo.
    pub tabs_bytes: u64,
    /// WebContent do painel de lives que não é de nenhuma aba.
    pub live_panel_bytes: u64,
    /// Rede e GPU do WebKit, comuns a todas as abas.
    pub shared_services_bytes: u64,
    pub total_bytes: u64,
    /// Processos conhecidos que não puderam ser medidos (ficam fora do total).
    pub unmeasured: usize,
    /// Abas sem processo associado (WebKit sem a SPI ou aba sem processo): fora do total.
    pub unassociated_tabs: usize,
    /// O WebKit informou algum serviço compartilhado (rede ou GPU).
    pub shared_services_reported: bool,
}

/// Resultado de uma amostra.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MemorySnapshot {
    pub tabs: HashMap<Uuid, TabMemory>,
    pub app: AppMemory,
    /// Processos distintos medidos nesta amostra.
    pub processes_measured: usize,
}

/// Associa cada aba ao seu processo e mede cada processo distinto uma vez.
pub fn attribute(input: &SampleInput, footprint: impl Fn(i32) -> Option<u64>) -> MemorySnapshot {
    let mut measured: BTreeMap<i32, Option<u64>> = BTreeMap::new();
    let mut measure = |pid: i32| *measured.entry(pid).or_insert_with(|| footprint(pid));

    // Quantas abas/painéis usam cada WebContent.
    let mut users: HashMap<i32, usize> = HashMap::new();
    for pid in input
        .tabs
        .iter()
        .filter_map(|(_, lookup)| lookup.pid())
        .chain(input.live_panel.and_then(ProcessLookup::pid))
    {
        *users.entry(pid).or_default() += 1;
    }

    let mut tabs = HashMap::new();
    let mut app = AppMemory::default();
    let mut counted: Vec<i32> = Vec::new();
    let mut unmeasured: Vec<i32> = Vec::new();
    let mut add = |pid: i32, bytes: Option<u64>, bucket: &mut u64| {
        if counted.contains(&pid) || unmeasured.contains(&pid) {
            return;
        }
        match bytes {
            Some(bytes) => {
                counted.push(pid);
                *bucket += bytes;
            }
            None => unmeasured.push(pid),
        }
    };

    for (account_id, lookup) in &input.tabs {
        let reading = match *lookup {
            ProcessLookup::Unsupported => TabMemory::Unavailable {
                reason: UnavailableReason::Unsupported,
            },
            ProcessLookup::NoProcess => TabMemory::Unavailable {
                reason: UnavailableReason::NoProcess,
            },
            ProcessLookup::Pid(pid) => {
                let bytes = measure(pid);
                add(pid, bytes, &mut app.tabs_bytes);
                match (bytes, users.get(&pid).copied().unwrap_or(1)) {
                    (None, _) => TabMemory::Unavailable {
                        reason: UnavailableReason::MeasureFailed,
                    },
                    (Some(bytes), 1) => TabMemory::Exclusive { pid, bytes },
                    (Some(bytes), n) => TabMemory::Shared {
                        pid,
                        bytes,
                        others: n - 1,
                    },
                }
            }
        };
        tabs.insert(*account_id, reading);
    }
    if let Some(pid) = input.live_panel.and_then(ProcessLookup::pid) {
        let bytes = measure(pid);
        add(pid, bytes, &mut app.live_panel_bytes);
    }
    for &pid in &input.shared_services {
        let bytes = measure(pid);
        add(pid, bytes, &mut app.shared_services_bytes);
    }
    let app_bytes = measure(input.app_pid);
    add(input.app_pid, app_bytes, &mut app.app_bytes);

    app.total_bytes =
        app.app_bytes + app.tabs_bytes + app.live_panel_bytes + app.shared_services_bytes;
    app.unmeasured = unmeasured.len();
    app.unassociated_tabs = input
        .tabs
        .iter()
        .filter(|(_, lookup)| lookup.pid().is_none())
        .count();
    app.shared_services_reported = !input.shared_services.is_empty();
    MemorySnapshot {
        tabs,
        app,
        processes_measured: measured.values().filter(|b| b.is_some()).count(),
    }
}

/// Quando alguma leitura está à vista; fora disso, a amostragem periódica para.
///
/// A barra lateral expandida mostra a RAM e o tempo de sessão em cada conta e o total do app
/// no rodapé; a compacta, na dica e no valor acessível das contas; a Grade, nos cabeçalhos.
/// O tempo de sessão anda no ritmo destas amostras, então também para fora de vista. Em Foco com a barra oculta, ou
/// com a janela fora da tela (oculta, minimizada ou coberta), não há leitura à vista.
pub fn readings_in_view(
    window_on_screen: bool,
    active_tabs: usize,
    sidebar: SidebarMode,
    view_mode: ViewMode,
    game_area_shown: bool,
) -> bool {
    window_on_screen
        && active_tabs > 0
        && (sidebar != SidebarMode::Hidden || (view_mode == ViewMode::Grid && game_area_shown))
}

/// `1234567890` → `"1.177 MiB"` (separador de milhar do português).
pub fn format_mib(bytes: u64) -> String {
    let mib = (bytes as f64 / MIB).round() as u64;
    let digits = mib.to_string();
    let mut out = String::with_capacity(digits.len() + 6);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(ch);
    }
    out.push_str(" MiB");
    out
}

fn others_text(others: usize) -> String {
    match others {
        1 => "outra aba".to_string(),
        n => format!("outras {n} abas"),
    }
}

/// Rótulo curto (rodapé da barra lateral): `RAM 412 MiB`, `RAM ⇄ 412 MiB` ou `RAM —`.
/// `None` é a aba ativa ainda sem amostra.
pub fn short_label(reading: Option<&TabMemory>) -> String {
    match reading {
        Some(TabMemory::Exclusive { bytes, .. }) => format!("RAM {}", format_mib(*bytes)),
        Some(TabMemory::Shared { bytes, .. }) => format!("RAM ⇄ {}", format_mib(*bytes)),
        _ => "RAM —".to_string(),
    }
}

/// Total medido do app no rodapé da barra lateral: `1.234 MiB`, ou `—` sem amostra.
pub fn app_total_label(app: Option<&AppMemory>) -> String {
    app.map_or_else(|| "—".to_string(), |app| format_mib(app.total_bytes))
}

/// Rótulo do cabeçalho do quadro, com espaço para escrever “compartilhada”.
pub fn tile_label(reading: Option<&TabMemory>) -> String {
    match reading {
        Some(TabMemory::Shared { bytes, .. }) => {
            format!("RAM {} compartilhada", format_mib(*bytes))
        }
        other => short_label(other),
    }
}

/// Valor para leitores de tela.
pub fn spoken(reading: Option<&TabMemory>) -> String {
    match reading {
        None => "memória ainda não medida".to_string(),
        Some(TabMemory::Exclusive { bytes, .. }) => format!("memória {}", format_mib(*bytes)),
        Some(TabMemory::Shared { bytes, others, .. }) => format!(
            "memória {}, processo compartilhado com {}",
            format_mib(*bytes),
            others_text(*others)
        ),
        Some(TabMemory::Unavailable { .. }) => "memória indisponível".to_string(),
    }
}

/// Explicação da dica: de onde vem o valor ou por que falta.
pub fn detail(reading: Option<&TabMemory>) -> String {
    match reading {
        None => "RAM ainda não medida".to_string(),
        Some(TabMemory::Exclusive { bytes, pid }) => format!(
            "RAM {} — memória física do processo WebContent {pid}, só desta aba",
            format_mib(*bytes)
        ),
        Some(TabMemory::Shared { bytes, pid, others }) => format!(
            "RAM {} — processo WebContent {pid} compartilhado com {}; o valor é do processo inteiro",
            format_mib(*bytes),
            others_text(*others)
        ),
        Some(TabMemory::Unavailable { reason }) => {
            format!("RAM indisponível: {}", reason.describe())
        }
    }
}

/// Resumo da memória medida do app (dica e ajuda acessível do total da barra lateral). Diz
/// que é a soma dos processos medidos e o que ficou de fora.
pub fn app_summary(app: &AppMemory) -> String {
    let services = if app.shared_services_reported {
        format!(
            "serviços compartilhados (rede e GPU, quando informados) {}",
            format_mib(app.shared_services_bytes)
        )
    } else {
        "rede e GPU não informados pelo WebKit".to_string()
    };
    let mut text = format!(
        "Memória medida do Idle Hub: {} — soma dos processos medidos: abas {}, {services}, app {}",
        format_mib(app.total_bytes),
        format_mib(app.tabs_bytes),
        format_mib(app.app_bytes),
    );
    if app.live_panel_bytes > 0 {
        text.push_str(&format!(", lives {}", format_mib(app.live_panel_bytes)));
    }
    if app.unassociated_tabs > 0 {
        text.push_str(&format!(
            "; {} aba(s) sem processo associado ficaram fora",
            app.unassociated_tabs
        ));
    }
    if app.unmeasured > 0 {
        text.push_str(&format!(
            "; {} processo(s) sem medição ficaram fora",
            app.unmeasured
        ));
    }
    text
}

/// Leitura de uma aba no socket de controle.
pub fn reading_json(reading: Option<&TabMemory>) -> Value {
    json!({
        "reading": reading,
        "mib": reading.and_then(TabMemory::bytes).map(|b| (b as f64 / MIB * 10.0).round() / 10.0),
        "label": short_label(reading),
        "tile_label": tile_label(reading),
        "spoken": spoken(reading),
        "detail": detail(reading),
    })
}

/// Memória física (`phys_footprint`) de um processo do mesmo usuário, em bytes.
#[cfg(target_os = "macos")]
pub fn phys_footprint(pid: i32) -> Option<u64> {
    use std::ffi::{c_int, c_void};

    /// `struct rusage_info_v2` de `<sys/resource.h>`.
    #[repr(C)]
    #[derive(Default)]
    struct RusageInfoV2 {
        uuid: [u8; 16],
        user_time: u64,
        system_time: u64,
        pkg_idle_wkups: u64,
        interrupt_wkups: u64,
        pageins: u64,
        wired_size: u64,
        resident_size: u64,
        phys_footprint: u64,
        proc_start_abstime: u64,
        proc_exit_abstime: u64,
        child_user_time: u64,
        child_system_time: u64,
        child_pkg_idle_wkups: u64,
        child_interrupt_wkups: u64,
        child_pageins: u64,
        child_elapsed_abstime: u64,
        diskio_bytesread: u64,
        diskio_byteswritten: u64,
    }
    const RUSAGE_INFO_V2: c_int = 2;
    extern "C" {
        // libproc, parte da libSystem.
        fn proc_pid_rusage(pid: c_int, flavor: c_int, buffer: *mut c_void) -> c_int;
    }
    if pid <= 0 {
        return None;
    }
    let mut info = RusageInfoV2::default();
    let rc =
        unsafe { proc_pid_rusage(pid, RUSAGE_INFO_V2, (&mut info as *mut RusageInfoV2).cast()) };
    (rc == 0).then_some(info.phys_footprint)
}

#[cfg(not(target_os = "macos"))]
pub fn phys_footprint(_pid: i32) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1024 * 1024;

    fn ids(n: usize) -> Vec<Uuid> {
        (0..n).map(|_| Uuid::new_v4()).collect()
    }

    fn sizes(pid: i32) -> Option<u64> {
        match pid {
            1 => Some(80 * MB),
            100..=199 => Some((pid as u64 - 99) * 100 * MB),
            500 => Some(30 * MB),
            501 => Some(20 * MB),
            _ => None,
        }
    }

    #[test]
    fn each_tab_gets_its_own_process_and_total_counts_everything_once() {
        let tabs = ids(4);
        let input = SampleInput {
            app_pid: 1,
            tabs: tabs
                .iter()
                .enumerate()
                .map(|(i, id)| (*id, ProcessLookup::Pid(100 + i as i32)))
                .collect(),
            live_panel: None,
            shared_services: vec![500, 501],
        };
        let snap = attribute(&input, sizes);
        for (i, id) in tabs.iter().enumerate() {
            assert_eq!(
                snap.tabs[id],
                TabMemory::Exclusive {
                    pid: 100 + i as i32,
                    bytes: (i as u64 + 1) * 100 * MB
                }
            );
        }
        assert_eq!(snap.app.tabs_bytes, 1000 * MB);
        assert_eq!(snap.app.shared_services_bytes, 50 * MB);
        assert_eq!(snap.app.app_bytes, 80 * MB);
        assert_eq!(snap.app.total_bytes, 1130 * MB);
        assert_eq!(snap.app.unmeasured, 0);
        assert_eq!(snap.processes_measured, 7);
    }

    #[test]
    fn shared_process_is_marked_on_every_tab_and_counted_once() {
        let tabs = ids(3);
        let input = SampleInput {
            app_pid: 1,
            tabs: vec![
                (tabs[0], ProcessLookup::Pid(100)),
                (tabs[1], ProcessLookup::Pid(100)),
                (tabs[2], ProcessLookup::Pid(101)),
            ],
            live_panel: Some(ProcessLookup::Pid(101)),
            shared_services: vec![],
        };
        let calls = std::cell::Cell::new(0);
        let snap = attribute(&input, |pid| {
            calls.set(calls.get() + 1);
            sizes(pid)
        });
        assert_eq!(calls.get(), 3, "cada processo distinto é medido uma vez");
        let shared = TabMemory::Shared {
            pid: 100,
            bytes: 100 * MB,
            others: 1,
        };
        assert_eq!(snap.tabs[&tabs[0]], shared);
        assert_eq!(snap.tabs[&tabs[1]], shared);
        // A aba que divide o processo com o painel de lives também é compartilhada.
        assert!(matches!(
            snap.tabs[&tabs[2]],
            TabMemory::Shared {
                pid: 101,
                others: 1,
                ..
            }
        ));
        assert_eq!(snap.app.tabs_bytes, 300 * MB);
        assert_eq!(
            snap.app.live_panel_bytes, 0,
            "o processo já foi contado nas abas"
        );
        assert_eq!(snap.app.total_bytes, 380 * MB);
    }

    #[test]
    fn missing_association_or_measurement_is_unavailable_and_left_out_of_total() {
        let tabs = ids(3);
        let input = SampleInput {
            app_pid: 1,
            tabs: vec![
                (tabs[0], ProcessLookup::Unsupported),
                (tabs[1], ProcessLookup::NoProcess),
                (tabs[2], ProcessLookup::Pid(999)),
            ],
            live_panel: Some(ProcessLookup::Pid(102)),
            shared_services: vec![999],
        };
        let snap = attribute(&input, sizes);
        let reason = |id: &Uuid| match snap.tabs[id] {
            TabMemory::Unavailable { reason } => reason,
            other => panic!("esperava indisponível, veio {other:?}"),
        };
        assert_eq!(reason(&tabs[0]), UnavailableReason::Unsupported);
        assert_eq!(reason(&tabs[1]), UnavailableReason::NoProcess);
        assert_eq!(reason(&tabs[2]), UnavailableReason::MeasureFailed);
        assert_eq!(snap.app.live_panel_bytes, 300 * MB);
        assert_eq!(
            snap.app.unmeasured, 1,
            "o PID 999 conta uma vez como sem medição"
        );
        assert_eq!(snap.app.unassociated_tabs, 2);
        assert_eq!(snap.app.total_bytes, 380 * MB);
        let summary = app_summary(&snap.app);
        assert!(
            summary.starts_with("Memória medida do Idle Hub: 380 MiB — soma dos processos medidos")
        );
        assert!(summary.contains("2 aba(s) sem processo associado ficaram fora"));
        assert!(summary.contains("1 processo(s) sem medição ficaram fora"));
    }

    #[test]
    fn webkit_without_selectors_says_what_the_sum_leaves_out() {
        // WebKit sem as SPIs: nenhuma aba nem serviço tem PID; só o app é medido.
        let tabs = ids(2);
        let input = SampleInput {
            app_pid: 1,
            tabs: tabs
                .iter()
                .map(|id| (*id, ProcessLookup::Unsupported))
                .collect(),
            live_panel: None,
            shared_services: vec![],
        };
        let snap = attribute(&input, sizes);
        assert!(snap.tabs.values().all(|r| matches!(
            r,
            TabMemory::Unavailable {
                reason: UnavailableReason::Unsupported
            }
        )));
        assert_eq!(snap.app.total_bytes, 80 * MB);
        assert_eq!(snap.app.unmeasured, 0, "sem PID não é falha de medição");
        assert_eq!(snap.app.unassociated_tabs, 2);
        assert!(!snap.app.shared_services_reported);
        assert_eq!(
            app_summary(&snap.app),
            "Memória medida do Idle Hub: 80 MiB — soma dos processos medidos: abas 0 MiB, \
             rede e GPU não informados pelo WebKit, app 80 MiB; \
             2 aba(s) sem processo associado ficaram fora"
        );
    }

    #[test]
    fn labels_distinguish_exclusive_shared_and_unavailable() {
        let excl = TabMemory::Exclusive {
            pid: 7,
            bytes: 412 * MB + 300_000,
        };
        let shared = TabMemory::Shared {
            pid: 7,
            bytes: 1234 * MB,
            others: 2,
        };
        let gone = TabMemory::Unavailable {
            reason: UnavailableReason::NoProcess,
        };
        assert_eq!(short_label(Some(&excl)), "RAM 412 MiB");
        assert_eq!(short_label(Some(&shared)), "RAM ⇄ 1.234 MiB");
        assert_eq!(short_label(Some(&gone)), "RAM —");
        assert_eq!(short_label(None), "RAM —");
        assert_eq!(tile_label(Some(&excl)), "RAM 412 MiB");
        assert_eq!(tile_label(Some(&shared)), "RAM 1.234 MiB compartilhada");
        assert_eq!(spoken(Some(&excl)), "memória 412 MiB");
        assert_eq!(
            spoken(Some(&shared)),
            "memória 1.234 MiB, processo compartilhado com outras 2 abas"
        );
        assert_eq!(spoken(Some(&gone)), "memória indisponível");
        assert_eq!(spoken(None), "memória ainda não medida");
        assert!(detail(Some(&gone)).contains("sem processo"));
        assert!(detail(Some(&shared)).contains("processo inteiro"));
    }

    #[test]
    fn mib_uses_binary_units_and_thousands_separator() {
        assert_eq!(format_mib(0), "0 MiB");
        assert_eq!(format_mib(MB / 2), "1 MiB");
        assert_eq!(format_mib(999 * MB), "999 MiB");
        assert_eq!(format_mib(1000 * MB), "1.000 MiB");
        assert_eq!(format_mib(1_234_567 * MB), "1.234.567 MiB");
        let app = AppMemory {
            total_bytes: 1234 * MB,
            ..AppMemory::default()
        };
        assert_eq!(app_total_label(Some(&app)), "1.234 MiB");
        assert_eq!(app_total_label(None), "—");
    }

    #[test]
    fn raw_pid_maps_to_lookup() {
        assert_eq!(
            ProcessLookup::from_raw_pid(true, 42),
            ProcessLookup::Pid(42)
        );
        assert_eq!(
            ProcessLookup::from_raw_pid(true, 0),
            ProcessLookup::NoProcess
        );
        assert_eq!(
            ProcessLookup::from_raw_pid(false, 42),
            ProcessLookup::Unsupported
        );
    }

    #[test]
    fn sampling_only_runs_with_a_reading_in_view() {
        use SidebarMode::*;
        use ViewMode::*;
        assert!(readings_in_view(true, 1, Expanded, Focus, true));
        assert!(readings_in_view(true, 1, Compact, Focus, true));
        assert!(readings_in_view(true, 1, Hidden, Grid, true));
        assert!(!readings_in_view(true, 1, Hidden, Focus, true));
        assert!(
            !readings_in_view(true, 1, Hidden, Grid, false),
            "painel cobre a Grade"
        );
        assert!(
            !readings_in_view(false, 4, Expanded, Grid, true),
            "janela fora da tela"
        );
        assert!(
            !readings_in_view(true, 0, Expanded, Grid, true),
            "nenhuma aba"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn phys_footprint_reads_own_process_without_privileges() {
        let own = phys_footprint(std::process::id() as i32).expect("medição do próprio processo");
        assert!(own > MB);
        assert_eq!(phys_footprint(0), None);
        assert_eq!(phys_footprint(-5), None);
    }
}

use std::env;
use std::path::PathBuf;

pub const MAX_SESSIONS: usize = 4;
pub const DEFAULT_PORT: u16 = 47_821;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchedulingPolicy {
    None,
    Throttle,
    Suspend,
}

impl SchedulingPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Throttle => "throttle",
            Self::Suspend => "suspend",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" => Ok(Self::None),
            "throttle" => Ok(Self::Throttle),
            "suspend" => Ok(Self::Suspend),
            other => Err(format!(
                "política de agendamento inválida '{other}'; use none, throttle ou suspend"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    Visible,
    Minimized,
    Hidden,
}

impl WindowState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Minimized => "minimized",
            Self::Hidden => "hidden",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "visible" | "focused" => Ok(Self::Visible),
            "minimized" => Ok(Self::Minimized),
            "hidden" | "background" | "closed" => Ok(Self::Hidden),
            other => Err(format!(
                "estado de janela inválido '{other}'; use visible, minimized ou hidden"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeWorkload {
    Standard,
    Canvas,
}

impl ProbeWorkload {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Canvas => "canvas",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "standard" => Ok(Self::Standard),
            "canvas" => Ok(Self::Canvas),
            other => Err(format!(
                "workload de teste inválido '{other}'; use standard ou canvas"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub sessions: usize,
    pub port: u16,
    pub state_dir: PathBuf,
    pub target_url: Option<String>,
    pub seed_probe_storage: bool,
    pub scheduling_policy: SchedulingPolicy,
    pub prevent_app_nap: bool,
    pub initial_window_state: WindowState,
    pub control_socket: Option<PathBuf>,
    pub probe_workload: ProbeWorkload,
    pub auto_exit_secs: Option<u64>,
    pub show_help: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            sessions: MAX_SESSIONS,
            port: DEFAULT_PORT,
            state_dir: default_state_dir(),
            target_url: None,
            seed_probe_storage: true,
            scheduling_policy: SchedulingPolicy::None,
            prevent_app_nap: true,
            initial_window_state: WindowState::Visible,
            control_socket: None,
            probe_workload: ProbeWorkload::Standard,
            auto_exit_secs: None,
            show_help: false,
        }
    }
}

impl AppConfig {
    pub fn from_args<I>(args: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = String>,
    {
        let mut config = Self::default();
        let mut iter = args.into_iter().skip(1);

        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "-h" | "--help" => {
                    config.show_help = true;
                    return Ok(config);
                }
                "--sessions" => {
                    let raw = next_value(&mut iter, "--sessions")?;
                    let parsed: usize = raw
                        .parse()
                        .map_err(|_| format!("valor inválido para --sessions: '{raw}'"))?;
                    if parsed > MAX_SESSIONS {
                        return Err(format!(
                            "--sessions aceita entre 0 e {MAX_SESSIONS}; recebido {parsed}"
                        ));
                    }
                    config.sessions = parsed;
                }
                "--port" => {
                    let raw = next_value(&mut iter, "--port")?;
                    config.port = raw
                        .parse()
                        .map_err(|_| format!("porta inválida para --port: '{raw}'"))?;
                }
                "--state-dir" => {
                    let raw = next_value(&mut iter, "--state-dir")?;
                    config.state_dir = PathBuf::from(raw);
                }
                "--url" => {
                    let raw = next_value(&mut iter, "--url")?;
                    if !(raw.starts_with("https://") || raw.starts_with("http://")) {
                        return Err(format!(
                            "--url deve iniciar com https:// ou http://; recebido '{raw}'"
                        ));
                    }
                    config.target_url = Some(raw);
                }
                "--verify-only" => {
                    config.seed_probe_storage = false;
                }
                "--scheduling-policy" => {
                    let raw = next_value(&mut iter, "--scheduling-policy")?;
                    config.scheduling_policy = SchedulingPolicy::parse(&raw)?;
                }
                "--allow-app-nap" => {
                    config.prevent_app_nap = false;
                }
                "--window-state" => {
                    let raw = next_value(&mut iter, "--window-state")?;
                    config.initial_window_state = WindowState::parse(&raw)?;
                }
                "--control-socket" => {
                    let raw = next_value(&mut iter, "--control-socket")?;
                    config.control_socket = Some(PathBuf::from(raw));
                }
                "--workload" => {
                    let raw = next_value(&mut iter, "--workload")?;
                    config.probe_workload = ProbeWorkload::parse(&raw)?;
                }
                "--auto-exit-secs" => {
                    let raw = next_value(&mut iter, "--auto-exit-secs")?;
                    let secs: u64 = raw
                        .parse()
                        .map_err(|_| format!("valor inválido para --auto-exit-secs: '{raw}'"))?;
                    config.auto_exit_secs = Some(secs);
                }
                other => {
                    return Err(format!(
                        "argumento desconhecido '{other}' (use --help para ver as opções)"
                    ));
                }
            }
        }

        Ok(config)
    }

    pub fn usage() -> &'static str {
        "Uso: idle-hub-webkit-probe [OPÇÕES]

Opções:
  --sessions <0..4>               Número de sessões WebKit simultâneas (padrão: 4)
  --port <porta>                  Porta fixa do servidor local de teste (padrão: 47821)
  --state-dir <dir>               Diretório para persistir os UUIDs dos perfis
  --url <https://...>             URL externa para abrir nos perfis isolados (jogo real)
  --verify-only                   Na página local de teste, apenas lê cookies/storage sem gravar
  --scheduling-policy <política>  WKInactiveSchedulingPolicy: none | throttle | suspend (padrão: none)
  --allow-app-nap                 Não cria asserção NSProcessInfo contra App Nap (para comparação)
  --window-state <estado>         Estado inicial: visible | minimized | hidden (padrão: visible)
  --workload <modo>               Carga da página de teste: standard | canvas (padrão: standard)
  --control-socket <caminho>      Socket Unix local para automação e leitura de telemetria
  --auto-exit-secs <seg>          Encerra o processo após N segundos
  -h, --help                      Mostra esta ajuda"
    }
}

fn next_value<I>(iter: &mut I, flag: &str) -> Result<String, String>
where
    I: Iterator<Item = String>,
{
    iter.next()
        .ok_or_else(|| format!("a opção {flag} exige um valor"))
}

pub fn default_state_dir() -> PathBuf {
    if let Ok(home) = env::var("HOME") {
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("IdleHubWebKitProbe")
    } else {
        PathBuf::from(".idle-hub-webkit-probe")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_defaults_cleanly() {
        let cfg = AppConfig::from_args(["idle-hub-webkit-probe".to_string()]).unwrap();
        assert_eq!(cfg.sessions, 4);
        assert_eq!(cfg.port, DEFAULT_PORT);
        assert!(cfg.seed_probe_storage);
        assert_eq!(cfg.scheduling_policy, SchedulingPolicy::None);
        assert!(cfg.prevent_app_nap);
        assert_eq!(cfg.initial_window_state, WindowState::Visible);
        assert_eq!(cfg.probe_workload, ProbeWorkload::Standard);
        assert!(cfg.target_url.is_none());
    }

    #[test]
    fn parses_all_flags() {
        let cfg = AppConfig::from_args([
            "bin".into(),
            "--sessions".into(),
            "1".into(),
            "--port".into(),
            "49000".into(),
            "--state-dir".into(),
            "/tmp/probe-state".into(),
            "--url".into(),
            "https://pmotschmann.github.io/Evolve/".into(),
            "--verify-only".into(),
            "--scheduling-policy".into(),
            "suspend".into(),
            "--allow-app-nap".into(),
            "--window-state".into(),
            "hidden".into(),
            "--workload".into(),
            "canvas".into(),
            "--control-socket".into(),
            "/tmp/probe.sock".into(),
            "--auto-exit-secs".into(),
            "30".into(),
        ])
        .unwrap();

        assert_eq!(cfg.sessions, 1);
        assert_eq!(cfg.port, 49000);
        assert_eq!(cfg.state_dir, PathBuf::from("/tmp/probe-state"));
        assert_eq!(
            cfg.target_url.as_deref(),
            Some("https://pmotschmann.github.io/Evolve/")
        );
        assert!(!cfg.seed_probe_storage);
        assert_eq!(cfg.scheduling_policy, SchedulingPolicy::Suspend);
        assert!(!cfg.prevent_app_nap);
        assert_eq!(cfg.initial_window_state, WindowState::Hidden);
        assert_eq!(cfg.probe_workload, ProbeWorkload::Canvas);
        assert_eq!(cfg.control_socket, Some(PathBuf::from("/tmp/probe.sock")));
        assert_eq!(cfg.auto_exit_secs, Some(30));
    }

    #[test]
    fn rejects_invalid_session_count() {
        let err =
            AppConfig::from_args(["bin".into(), "--sessions".into(), "5".into()]).unwrap_err();
        assert!(err.contains("entre 0 e 4"));
    }

    #[test]
    fn rejects_non_http_url() {
        let err = AppConfig::from_args(["bin".into(), "--url".into(), "file:///etc/passwd".into()])
            .unwrap_err();
        assert!(err.contains("https://"));
    }
}

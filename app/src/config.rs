use std::env;
use std::path::PathBuf;

pub const DEFAULT_DB_FILENAME: &str = "idle-hub.sqlite3";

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub state_dir: PathBuf,
    pub db_path: PathBuf,
    pub scheduling_policy: SchedulingPolicy,
    pub prevent_app_nap: bool,
    pub initial_window_state: WindowState,
    pub control_socket: Option<PathBuf>,
    pub auto_exit_secs: Option<u64>,
    pub show_help: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        let state_dir = default_state_dir();
        let db_path = state_dir.join(DEFAULT_DB_FILENAME);
        Self {
            state_dir,
            db_path,
            scheduling_policy: SchedulingPolicy::None,
            prevent_app_nap: true,
            initial_window_state: WindowState::Visible,
            control_socket: None,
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
        let mut explicit_db_path = false;
        let mut iter = args.into_iter().skip(1);

        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "-h" | "--help" => {
                    config.show_help = true;
                    return Ok(config);
                }
                "--state-dir" => {
                    let raw = next_value(&mut iter, "--state-dir")?;
                    config.state_dir = PathBuf::from(raw);
                    if !explicit_db_path {
                        config.db_path = config.state_dir.join(DEFAULT_DB_FILENAME);
                    }
                }
                "--db-path" => {
                    let raw = next_value(&mut iter, "--db-path")?;
                    config.db_path = PathBuf::from(raw);
                    explicit_db_path = true;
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
        "Uso: idle-hub [OPÇÕES]

Opções:
  --state-dir <dir>               Diretório de dados locais (padrão: ~/Library/Application Support/IdleHub)
  --db-path <arquivo>             Caminho explícito do banco SQLite local
  --scheduling-policy <política>  WKInactiveSchedulingPolicy: none | throttle | suspend (padrão: none)
  --allow-app-nap                 Não cria asserção NSProcessInfo contra App Nap
  --window-state <estado>         Estado inicial: visible | minimized | hidden (padrão: visible)
  --control-socket <caminho>      Socket Unix local para automação e validação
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
            .join("IdleHub")
    } else {
        PathBuf::from(".idle-hub")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_defaults_cleanly() {
        let cfg = AppConfig::from_args(["idle-hub".to_string()]).unwrap();
        assert_eq!(cfg.scheduling_policy, SchedulingPolicy::None);
        assert!(cfg.prevent_app_nap);
        assert_eq!(cfg.initial_window_state, WindowState::Visible);
        assert_eq!(cfg.db_path, cfg.state_dir.join(DEFAULT_DB_FILENAME));
        assert!(cfg.control_socket.is_none());
    }

    #[test]
    fn derives_db_path_from_state_dir_unless_explicit() {
        let cfg = AppConfig::from_args([
            "idle-hub".into(),
            "--state-dir".into(),
            "/tmp/ih-state".into(),
        ])
        .unwrap();
        assert_eq!(cfg.state_dir, PathBuf::from("/tmp/ih-state"));
        assert_eq!(cfg.db_path, PathBuf::from("/tmp/ih-state/idle-hub.sqlite3"));

        let cfg2 = AppConfig::from_args([
            "idle-hub".into(),
            "--db-path".into(),
            "/tmp/custom.sqlite3".into(),
            "--state-dir".into(),
            "/tmp/ih-state".into(),
        ])
        .unwrap();
        assert_eq!(cfg2.db_path, PathBuf::from("/tmp/custom.sqlite3"));
    }

    #[test]
    fn rejects_unknown_flags() {
        let err = AppConfig::from_args(["idle-hub".into(), "--bogus".into()]).unwrap_err();
        assert!(err.contains("argumento desconhecido"));
    }
}

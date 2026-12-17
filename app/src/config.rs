use std::env;
use std::path::PathBuf;

use crate::device_link::{
    default_mac_device_name, sanitize_device_name, validate_hub_url, DEFAULT_HUB_URL,
};
use crate::keychain::{DEFAULT_KEYCHAIN_SERVICE, DEFAULT_LOGIN_VAULT_SERVICE};

pub const DEFAULT_DB_FILENAME: &str = "idle-hub.sqlite3";
pub const DEFAULT_GIT_SHA: &str = "unknown";
pub const DEFAULT_RECONNECT_BACKOFF_MS: &[u64] = &[2_000, 5_000, 15_000];
const MAX_BACKOFF_STEPS: usize = 10;
const MAX_BACKOFF_STEP_MS: u64 = 300_000;

pub fn compile_time_git_sha() -> &'static str {
    option_env!("IDLE_HUB_GIT_SHA")
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(DEFAULT_GIT_SHA)
}

pub fn compile_time_default_hub_url() -> Option<&'static str> {
    option_env!("IDLE_HUB_DEFAULT_URL")
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

pub fn resolve_default_hub_url(
    runtime_env: Option<&str>,
    compile_time_env: Option<&str>,
) -> String {
    if let Some(valid) = runtime_env.and_then(|v| validate_hub_url(v).ok()) {
        return valid;
    }
    if let Some(valid) = compile_time_env.and_then(|v| validate_hub_url(v).ok()) {
        return valid;
    }
    DEFAULT_HUB_URL.to_string()
}

pub fn effective_default_hub_url() -> String {
    let runtime = env::var("IDLE_HUB_SERVER_URL").ok();
    resolve_default_hub_url(runtime.as_deref(), compile_time_default_hub_url())
}

pub fn version_string() -> String {
    format!(
        "{} {} ({})",
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        compile_time_git_sha()
    )
}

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
    pub hub_url: String,
    pub keychain_service: String,
    /// Serviço dos itens do cofre de logins de jogos nas Chaves do macOS.
    pub login_vault_service: String,
    pub device_name: String,
    pub scheduling_policy: SchedulingPolicy,
    pub prevent_app_nap: bool,
    pub initial_window_state: WindowState,
    pub control_socket: Option<PathBuf>,
    pub auto_exit_secs: Option<u64>,
    pub reconnect_backoff_ms: Vec<u64>,
    pub trust_loopback_tls_for_testing: bool,
    pub capture_browser_url_for_testing: bool,
    pub skip_activation_for_testing: bool,
    /// Só testes: mostra a janela sem ativar o app nem tomar o teclado de quem usa o Mac.
    pub no_activate_for_testing: bool,
    pub show_help: bool,
    pub show_version: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        let state_dir = default_state_dir();
        let db_path = state_dir.join(DEFAULT_DB_FILENAME);
        let hub_url = effective_default_hub_url();
        Self {
            state_dir,
            db_path,
            hub_url,
            keychain_service: DEFAULT_KEYCHAIN_SERVICE.to_string(),
            login_vault_service: DEFAULT_LOGIN_VAULT_SERVICE.to_string(),
            device_name: default_mac_device_name(),
            scheduling_policy: SchedulingPolicy::None,
            prevent_app_nap: true,
            initial_window_state: WindowState::Visible,
            control_socket: None,
            auto_exit_secs: None,
            reconnect_backoff_ms: DEFAULT_RECONNECT_BACKOFF_MS.to_vec(),
            trust_loopback_tls_for_testing: false,
            capture_browser_url_for_testing: false,
            skip_activation_for_testing: false,
            no_activate_for_testing: false,
            show_help: false,
            show_version: false,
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
                "-V" | "--version" => {
                    config.show_version = true;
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
                "--hub-url" => {
                    let raw = next_value(&mut iter, "--hub-url")?;
                    config.hub_url = validate_hub_url(&raw)?;
                }
                "--keychain-service" => {
                    let raw = next_value(&mut iter, "--keychain-service")?;
                    config.keychain_service = parse_keychain_service(&raw, "--keychain-service")?;
                }
                "--login-vault-service" => {
                    let raw = next_value(&mut iter, "--login-vault-service")?;
                    config.login_vault_service =
                        parse_keychain_service(&raw, "--login-vault-service")?;
                }
                "--device-name" => {
                    let raw = next_value(&mut iter, "--device-name")?;
                    config.device_name = sanitize_device_name(Some(&raw));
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
                "--reconnect-backoff-ms" => {
                    let raw = next_value(&mut iter, "--reconnect-backoff-ms")?;
                    config.reconnect_backoff_ms = parse_backoff_ms(&raw)?;
                }
                "--trust-loopback-tls-for-testing" => {
                    config.trust_loopback_tls_for_testing = true;
                }
                "--capture-browser-url-for-testing" => {
                    config.capture_browser_url_for_testing = true;
                }
                "--skip-activation-for-testing" => {
                    config.skip_activation_for_testing = true;
                }
                "--no-activate-for-testing" => {
                    config.no_activate_for_testing = true;
                }
                other if other.starts_with("-psn_") => {
                    // Argumento legado do LaunchServices do macOS ao abrir bundles .app.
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
  --state-dir <dir>                  Diretório de dados locais (padrão: ~/Library/Application Support/IdleHub)
  --db-path <arquivo>                Caminho explícito do banco SQLite local
  --hub-url <url>                    Endereço base do servidor do Idle Hub (padrão: IDLE_HUB_SERVER_URL, IDLE_HUB_DEFAULT_URL de compilação ou http://127.0.0.1:3000)
  --keychain-service <serviço>       Identificador de serviço nas Chaves do macOS (padrão: com.idlehub.macos.device-link)
  --login-vault-service <serviço>    Serviço do cofre de logins nas Chaves do macOS (padrão: com.idlehub.macos.game-login)
  --device-name <nome>               Nome deste Mac exibido ao vincular
  --scheduling-policy <política>     WKInactiveSchedulingPolicy: none | throttle | suspend (padrão: none)
  --allow-app-nap                    Não cria asserção NSProcessInfo contra App Nap
  --window-state <estado>            Estado inicial: visible | minimized | hidden (padrão: visible)
  --control-socket <caminho>         Socket Unix local para automação e validação
  --auto-exit-secs <seg>             Encerra o processo após N segundos
  --reconnect-backoff-ms <csv>       Atrasos de reconexão em ms separados por vírgula (padrão: 2000,5000,15000)
  --trust-loopback-tls-for-testing   Aceita certificado TLS local apenas em 127.0.0.1/localhost para testes E2E
  --capture-browser-url-for-testing  Captura a URL de vínculo sem abrir aba no navegador externo em testes E2E
  --skip-activation-for-testing      Ignora tela inicial de ativação apenas em suítes locais de regressão
  --no-activate-for-testing          Mostra a janela sem ativar o app nem tirar o foco do teclado de outro app (suítes locais)
  -V, --version                      Mostra a versão e o SHA embutido
  -h, --help                         Mostra esta ajuda"
    }
}

pub fn parse_backoff_ms(raw: &str) -> Result<Vec<u64>, String> {
    let mut values = Vec::new();
    for part in raw.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            return Err(format!(
                "valor inválido para --reconnect-backoff-ms: '{raw}' (use inteiros positivos separados por vírgula)"
            ));
        }
        let ms: u64 = trimmed.parse().map_err(|_| {
            format!("valor inválido '{trimmed}' em --reconnect-backoff-ms (esperado inteiro em ms)")
        })?;
        if ms == 0 || ms > MAX_BACKOFF_STEP_MS {
            return Err(format!(
                "atraso fora do intervalo permitido (1..={MAX_BACKOFF_STEP_MS} ms): {ms}"
            ));
        }
        values.push(ms);
    }
    if values.is_empty() || values.len() > MAX_BACKOFF_STEPS {
        return Err(format!(
            "--reconnect-backoff-ms exige entre 1 e {MAX_BACKOFF_STEPS} tentativas"
        ));
    }
    Ok(values)
}

fn next_value<I>(iter: &mut I, flag: &str) -> Result<String, String>
where
    I: Iterator<Item = String>,
{
    iter.next()
        .ok_or_else(|| format!("a opção {flag} exige um valor"))
}

fn parse_keychain_service(raw: &str, flag: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return Err(format!("{flag} inválido"));
    }
    Ok(trimmed.to_string())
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
        assert_eq!(cfg.reconnect_backoff_ms, vec![2_000, 5_000, 15_000]);
        assert!(!cfg.trust_loopback_tls_for_testing);
        assert_eq!(cfg.login_vault_service, DEFAULT_LOGIN_VAULT_SERVICE);
    }

    #[test]
    fn parses_custom_reconnect_backoff_and_test_tls_flag() {
        let cfg = AppConfig::from_args([
            "idle-hub".into(),
            "--reconnect-backoff-ms".into(),
            "250, 600, 1200".into(),
            "--trust-loopback-tls-for-testing".into(),
        ])
        .unwrap();
        assert_eq!(cfg.reconnect_backoff_ms, vec![250, 600, 1200]);
        assert!(cfg.trust_loopback_tls_for_testing);

        assert!(AppConfig::from_args([
            "idle-hub".into(),
            "--reconnect-backoff-ms".into(),
            "0,500".into(),
        ])
        .is_err());
        assert!(AppConfig::from_args([
            "idle-hub".into(),
            "--reconnect-backoff-ms".into(),
            "abc".into(),
        ])
        .is_err());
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

    #[test]
    fn parses_hub_url_keychain_service_and_device_name() {
        let cfg = AppConfig::from_args([
            "idle-hub".into(),
            "--hub-url".into(),
            "https://hub.example.com/".into(),
            "--keychain-service".into(),
            "com.idlehub.e2e".into(),
            "--login-vault-service".into(),
            "com.idlehub.e2e.login".into(),
            "--device-name".into(),
            "Mac Studio M4".into(),
            "--capture-browser-url-for-testing".into(),
        ])
        .unwrap();
        assert_eq!(cfg.hub_url, "https://hub.example.com");
        assert_eq!(cfg.keychain_service, "com.idlehub.e2e");
        assert_eq!(cfg.login_vault_service, "com.idlehub.e2e.login");
        assert_eq!(cfg.device_name, "Mac Studio M4");
        assert!(cfg.capture_browser_url_for_testing);
        assert!(!cfg.skip_activation_for_testing);
        assert!(!cfg.no_activate_for_testing, "desligada por padrão");

        let cfg = AppConfig::from_args([
            "idle-hub".into(),
            "--skip-activation-for-testing".into(),
            "--no-activate-for-testing".into(),
        ])
        .unwrap();
        assert!(cfg.skip_activation_for_testing);
        assert!(cfg.no_activate_for_testing);
        assert!(AppConfig::usage().contains("--no-activate-for-testing"));

        assert!(AppConfig::from_args([
            "idle-hub".into(),
            "--hub-url".into(),
            "http://remoto.example.com".into(),
        ])
        .is_err());
    }

    #[test]
    fn resolves_default_hub_url_with_runtime_compile_time_and_fallback_precedence() {
        assert_eq!(
            resolve_default_hub_url(
                Some("https://runtime.example.com/"),
                Some("https://compiled.example.com/")
            ),
            "https://runtime.example.com"
        );
        assert_eq!(
            resolve_default_hub_url(None, Some("https://compiled.example.com/")),
            "https://compiled.example.com"
        );
        assert_eq!(
            resolve_default_hub_url(
                Some("http://inseguro.example.com"),
                Some("https://compiled.example.com")
            ),
            "https://compiled.example.com"
        );
        assert_eq!(
            resolve_default_hub_url(None, Some("http://inseguro.example.com")),
            DEFAULT_HUB_URL
        );
        assert_eq!(resolve_default_hub_url(None, None), DEFAULT_HUB_URL);
    }

    #[test]
    fn parses_version_flag_and_ignores_macos_psn_argument() {
        let cfg = AppConfig::from_args(["idle-hub".into(), "--version".into()]).unwrap();
        assert!(cfg.show_version);
        assert!(!cfg.show_help);
        assert!(version_string().starts_with("idle-hub "));

        let short_cfg = AppConfig::from_args(["idle-hub".into(), "-V".into()]).unwrap();
        assert!(short_cfg.show_version);

        let psn_cfg = AppConfig::from_args(["idle-hub".into(), "-psn_0_123456".into()]).unwrap();
        assert!(!psn_cfg.show_help);
        assert!(!psn_cfg.show_version);
    }
}

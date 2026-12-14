use std::env;
use std::process::ExitCode;

use idle_hub_webkit_probe::config::AppConfig;

fn main() -> ExitCode {
    let config = match AppConfig::from_args(env::args()) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("Erro: {err}\n\n{}", AppConfig::usage());
            return ExitCode::from(2);
        }
    };

    if config.show_help {
        println!("{}", AppConfig::usage());
        return ExitCode::SUCCESS;
    }

    #[cfg(target_os = "macos")]
    {
        if let Err(err) = idle_hub_webkit_probe::macos_app::run(config) {
            eprintln!("Erro ao executar protótipo WebKit: {err}");
            return ExitCode::FAILURE;
        }
        ExitCode::SUCCESS
    }

    #[cfg(not(target_os = "macos"))]
    {
        eprintln!("Este protótipo requer macOS 14+ com AppKit e WebKit.");
        ExitCode::FAILURE
    }
}

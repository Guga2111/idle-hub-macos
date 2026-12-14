use std::env;
use std::process::ExitCode;

use idle_hub::config::AppConfig;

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

    if config.show_version {
        println!("{}", idle_hub::config::version_string());
        return ExitCode::SUCCESS;
    }

    #[cfg(target_os = "macos")]
    {
        if let Err(err) = idle_hub::macos_app::run(config) {
            eprintln!("Erro ao executar Idle Hub: {err}");
            return ExitCode::FAILURE;
        }
        ExitCode::SUCCESS
    }

    #[cfg(not(target_os = "macos"))]
    {
        eprintln!("Idle Hub requer macOS 14+ com AppKit e WebKit.");
        ExitCode::FAILURE
    }
}

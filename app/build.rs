use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=Info.plist");
    println!("cargo:rerun-if-env-changed=IDLE_HUB_DEFAULT_URL");
    println!("cargo:rerun-if-env-changed=IDLE_HUB_GIT_SHA");

    if let Ok(raw_url) = env::var("IDLE_HUB_DEFAULT_URL") {
        let trimmed = raw_url.trim();
        if !trimmed.is_empty() {
            validate_compile_time_default_hub_url(trimmed);
        }
    }

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" {
        let manifest_dir =
            PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
        let info_plist = manifest_dir.join("Info.plist");
        println!(
            "cargo:rustc-link-arg-bin=idle-hub=-Wl,-sectcreate,__TEXT,__info_plist,{}",
            info_plist.display()
        );
        println!("cargo:rustc-link-lib=framework=UserNotifications");
        println!("cargo:rustc-link-lib=framework=Security");
    }
}

fn validate_compile_time_default_hub_url(url: &str) {
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        panic!(
            "IDLE_HUB_DEFAULT_URL inválido '{url}': não pode conter espaços ou caracteres de controle"
        );
    }
    if url.contains('?') || url.contains('#') || url.contains('@') {
        panic!(
            "IDLE_HUB_DEFAULT_URL inválido '{url}': não deve conter credenciais, query string ou fragmento"
        );
    }
    if let Some(rest) = url.strip_prefix("https://") {
        let host = rest.split('/').next().unwrap_or("");
        if host.is_empty() {
            panic!("IDLE_HUB_DEFAULT_URL inválido '{url}': host ausente");
        }
        return;
    }
    if let Some(rest) = url.strip_prefix("http://") {
        let authority = rest.split('/').next().unwrap_or("");
        let is_loopback = authority == "127.0.0.1"
            || authority.starts_with("127.0.0.1:")
            || authority.eq_ignore_ascii_case("localhost")
            || authority
                .get(..10)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("localhost:"))
            || authority == "[::1]"
            || authority.starts_with("[::1]:");
        if is_loopback {
            return;
        }
    }
    panic!(
        "IDLE_HUB_DEFAULT_URL inválido '{url}': em produção informe uma URL https:// válida (http:// é permitido apenas em loopback local)"
    );
}

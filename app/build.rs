use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=Info.plist");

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

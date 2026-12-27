use std::path::Path;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(has_export)");
    println!("cargo::rerun-if-changed=src/ui_export.rs");
    println!("cargo::rerun-if-changed=src/suite_export.rs");
    if Path::new("src/ui_export.rs").exists() && Path::new("src/suite_export.rs").exists() {
        println!("cargo::rustc-cfg=has_export");
    }
}

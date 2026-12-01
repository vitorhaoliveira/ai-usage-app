fn main() {
    println!("cargo:rerun-if-env-changed=AI_USAGE_SERVER");
    tauri_build::build()
}

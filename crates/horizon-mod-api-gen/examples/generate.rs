//! Writes the generated client mod API, and the plugin bridge made from it, into a folder, to look at them
//! without building the game:
//!
//!     cargo run -p horizon-mod-api-gen --example generate -- /tmp/generated
fn main() {
    let out = std::env::args().nth(1).expect("an output folder");
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::create_dir_all(&out).expect("creating the folder");
    horizon_mod_api_gen::generate_with_bridge(&root, std::path::Path::new(&out))
        .expect("generating the mod API and the bridge");
}

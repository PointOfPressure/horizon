//! Generates the bridge (`mod_api_js_bridge.rs`) from the same hook catalogue and signatures the game's own
//! `Hooks` trait is generated from, so the two always agree.
fn main() {
    let root =
        std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    horizon_mod_api_gen::generate_with_bridge(&root, &out_dir)
        .expect("generating the plugin bridge");
}

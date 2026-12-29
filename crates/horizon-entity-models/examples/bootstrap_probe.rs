//! `cargo run --release -p horizon-entity-models --example bootstrap_probe -- client.jar [library.jar ...]`
//! Feasibility probe: does the interpreter get through Mojang's `Bootstrap.bootStrap()`?
fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    let files: Vec<Vec<u8>> = paths
        .iter()
        .map(|p| std::fs::read(p).expect("read a jar"))
        .collect();
    let libs: Vec<&[u8]> = files[1..].iter().map(Vec::as_slice).collect();
    match horizon_entity_models::bootstrap_probe(&files[0], &libs) {
        Ok(()) => println!("bootstrap ran to the end"),
        Err(e) => println!("stopped: {e}"),
    }
}

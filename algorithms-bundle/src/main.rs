fn main() {
    let entries = algorithms_bundle::animations();
    std::process::exit(anim_core::run_cli(
        "Algorithms Terminal Animations Studio (Ratatui + Rust)",
        &entries,
    ));
}

fn main() {
    let entries = gameplay_bundle::animations();
    std::process::exit(anim_core::run_cli(
        "Gameplay Terminal Animations Studio (Ratatui + Rust)",
        &entries,
    ));
}

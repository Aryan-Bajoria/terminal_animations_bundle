fn main() {
    let entries = matrixes_bundle::animations();
    std::process::exit(anim_core::run_cli(
        "Matrixes Terminal Animations Studio (Ratatui + Rust)",
        &entries,
    ));
}

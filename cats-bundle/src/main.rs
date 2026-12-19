fn main() {
    let entries = cats_bundle::animations();
    std::process::exit(anim_core::run_cli(
        "Cats Terminal Animations Studio (Ratatui + Rust)",
        &entries,
    ));
}

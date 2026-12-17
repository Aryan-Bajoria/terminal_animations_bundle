fn main() {
    let entries = engineering_bundle::animations();
    std::process::exit(anim_core::run_cli(
        "Engineering Terminal Animations Studio (Ratatui + Rust)",
        &entries,
    ));
}

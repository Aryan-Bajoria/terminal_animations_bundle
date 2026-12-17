fn main() {
    let entries = christmas_bundle::animations();
    std::process::exit(anim_core::run_cli(
        "Christmas Terminal Animations Studio (Ratatui + Rust)",
        &entries,
    ));
}

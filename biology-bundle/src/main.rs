fn main() {
    let entries = biology_bundle::animations();
    std::process::exit(anim_core::run_cli(
        "Biology Terminal Animations Studio (Ratatui + Rust)",
        &entries,
    ));
}

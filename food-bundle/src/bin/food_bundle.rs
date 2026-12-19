fn main() {
    let entries = food_bundle::animations();
    std::process::exit(anim_core::run_cli(
        "Food Terminal Animations Studio (Ratatui + Rust)",
        &entries,
    ));
}

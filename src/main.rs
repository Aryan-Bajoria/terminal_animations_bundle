fn main() {
    let entries = anim_studio::all_animations();
    std::process::exit(anim_core::run_cli(
        "Terminal Animations Studio (Ratatui + Rust)",
        &entries,
    ));
}

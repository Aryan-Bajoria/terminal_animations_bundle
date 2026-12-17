fn main() {
    let mut entries = christmas_bundle::animations();
    entries.extend(engineering_bundle::animations());
    std::process::exit(anim_core::run_cli(
        "Terminal Animations Studio (Ratatui + Rust)",
        &entries,
    ));
}

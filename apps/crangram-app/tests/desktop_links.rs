//! A desktop host reads the same schemes as the native packages.

#[test]
fn desktop_launcher_offers_telegram_links_without_claiming_browser_schemes() {
    let launcher = crangram_app::build_launcher();
    assert_eq!(launcher.capabilities().links, &["tg"]);
}

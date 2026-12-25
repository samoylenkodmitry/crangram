//! iOS entry point for CranGram.

fn main() {
    if let Err(err) = cranpose_services::set_application_id(crangram_app::APP_ID) {
        log::warn!("failed to set application id: {err}");
    }
    crangram_app::build_launcher().run(crangram_ui::CrangramApp);
}

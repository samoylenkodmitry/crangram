//! Desktop entry point for CranGram.

fn main() -> anyhow::Result<()> {
    cranpose_services::set_application_id(crangram_app::APP_ID)
        .map_err(|err| anyhow::anyhow!("invalid application id: {err}"))?;
    crangram_app::build_launcher()
        .try_run(crangram_ui::CrangramApp)
        .map_err(|err| anyhow::anyhow!("{err}"))
}

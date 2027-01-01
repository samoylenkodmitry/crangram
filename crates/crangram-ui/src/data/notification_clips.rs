//! Notification clips share a serial device queue with a single collector.
//! File IO and decoding run on the IO dispatcher, independent of the settings page.
use coroflow::{Dispatchers, FlowExt, MainScope, with_context};
use crangram_client::{
    ClientCommand,
    notify_settings::{RingtoneJob, RingtoneOperation, RingtoneResult},
};

use super::TelegramRepository;

pub(super) fn start(repo: TelegramRepository, scope: &MainScope) {
    let jobs = repo
        .notify_settings()
        .map(|settings| settings.ringtone_job)
        .distinct_until_changed();
    scope.launch(async move {
        jobs.collect_async(move |job| async move {
            let Some(job) = job else { return };
            let work = job.clone();
            let result = with_context(&Dispatchers::io(), async move { perform(&work) })
                .await
                .unwrap_or(RingtoneResult::Failed);
            repo.dispatch(ClientCommand::RingtoneFinished { job, result });
        })
        .await;
    });
}

fn perform(job: &RingtoneJob) -> RingtoneResult {
    use RingtoneResult::{Absent, Failed, Ready, Unsupported};
    let result = match &job.operation {
        RingtoneOperation::Check => job.clip.is_installed(),
        RingtoneOperation::Remove => job.clip.remove().map(|()| false),
        RingtoneOperation::Install(bytes) => {
            return match cranpose::install_notification_clip(&job.clip, bytes.to_arc()) {
                Ok(()) => Ready,
                Err(cranpose_services::MediaError::Unsupported) => Unsupported,
                Err(_) => Failed,
            };
        }
    };
    match result {
        Ok(true) => Ready,
        Ok(false) => Absent,
        Err(error) if error.kind() == std::io::ErrorKind::Unsupported => Unsupported,
        Err(_) => Failed,
    }
}

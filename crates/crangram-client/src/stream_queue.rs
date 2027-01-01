//! The requests for the parts of files that play or load to the disk.

mod playback_rate;

use std::collections::BTreeMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::api::{enums, functions};
use cranpose_services::{MediaDemand, ProgressiveMedia};
use playback_rate::PlaybackRate;

use crate::{
    cdn::{CdnRoute, Proof},
    media::{
        CdnHomeRequest, DOWNLOAD_PART_BYTES, DownloadTarget, OutboundCdnDownloadPart,
        OutboundDownloadPart,
    },
};

/// The bytes of one part. A request to a data center asks for one part.
pub(crate) const PART_BYTES: u64 = DOWNLOAD_PART_BYTES as u64;

const MOST_REQUESTS_PER_DC: usize = 8;
const MOST_RETRIES: u8 = 5;
const RETRY_AFTER_MS: u64 = 1_000;
// Telegram writes `FILE_REFERENCE_EXPIRED`, `FILE_REFERENCE_INVALID` and `FILE_REFERENCE_EMPTY`.
const EXPIRED_REFERENCE: &str = "FILE_REFERENCE_";

/// The kind of data center that has the next part of a file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PartSource {
    /// The data center of the account or of the file.
    Storage,
    /// A CDN data center after a redirect.
    Cdn,
}

/// Who needs the parts of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartsFor {
    /// A player. The file that a player opened last goes first.
    Playback,
    /// A download to the disk. It gets the requests that no player needs.
    Download,
}

/// Gives out the numbers of jobs and requests.
#[derive(Default)]
pub(crate) struct Ids(u64);

impl Ids {
    pub(crate) fn next(&mut self) -> u64 {
        let id = self.0;
        self.0 = self.0.wrapping_add(1);
        id
    }
}

/// The files whose parts load now. The last one goes first.
#[derive(Default)]
pub(crate) struct StreamQueue {
    jobs: Vec<StreamJob>,
    pub(crate) wake: Option<coroflow::Sender<()>>,
}

struct StreamJob {
    id: u64,
    reader: PartsFor,
    demand: MediaDemand,
    target: DownloadTarget,
    dc_id: i16,
    cdn: Option<CdnFile>,
    requests: Vec<Request>,
    rate: Option<PlaybackRate>,
    retries: u8,
    wait_until_ms: Option<u64>,
    reference: Reference,
}

/// The file reference in the target of a job. Telegram lets it expire after some time.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reference {
    Valid,
    Expired,
    /// The home data center has a question for the message with a new reference.
    Asked,
}

struct Request {
    id: u64,
    part: u64,
}

struct CdnFile {
    route: CdnRoute,
    unproven: BTreeMap<u64, Vec<u8>>,
    question: Option<Question>,
    asked: bool,
    reuploads: u8,
}

/// What the home data center has to do for a file on a CDN data center.
enum Question {
    Hashes(i64),
    Reupload(Vec<u8>),
}

impl StreamQueue {
    pub(crate) fn observe_video(&mut self, target: &DownloadTarget, reader: &crate::MediaStream) {
        if let Some(job) = self
            .jobs
            .iter_mut()
            .find(|job| job.target.is_same_document(target))
        {
            job.rate = Some(PlaybackRate::new(reader.pending_reader()));
        }
    }

    pub(crate) fn retry_ms(&self) -> Option<u64> {
        self.jobs.iter().filter_map(|job| job.wait_until_ms).min()
    }

    pub(crate) fn resume_due(&mut self, now_ms: u64) {
        for job in &mut self.jobs {
            job.wait_until_ms.take_if(|at| *at <= now_ms);
        }
    }

    pub(crate) fn open(
        &mut self,
        id: u64,
        media: &ProgressiveMedia,
        target: DownloadTarget,
        reader: PartsFor,
    ) {
        self.drop_closed();
        let known = self
            .jobs
            .iter()
            .position(|job| job.target.is_same_document(&target));
        if let Some(at) = known {
            if reader == PartsFor::Playback {
                self.jobs[at].reader = PartsFor::Playback;
                self.jobs[at..].rotate_left(1);
            }
            return;
        }
        let Some(mut demand) = media.take_demand() else {
            return;
        };
        // The parts of a file from a secret chat are encrypted, and a player cannot read them.
        if !matches!(target, DownloadTarget::CloudDocument { .. }) {
            demand.fail("the file has to load whole");
            return;
        }
        if let Some(signal) = self.wake.clone() {
            demand.on_change(move || {
                let _ = signal.try_send(());
            });
        }
        let job = StreamJob {
            id,
            reader,
            demand,
            dc_id: target.dc_id().max(1),
            target,
            cdn: None,
            requests: Vec::new(),
            rate: None,
            retries: 0,
            wait_until_ms: None,
            reference: Reference::Valid,
        };
        match reader {
            PartsFor::Playback => self.jobs.push(job),
            PartsFor::Download => self.jobs.insert(0, job),
        }
    }

    /// Promotes a queued download job to the highest priority among background downloads
    /// (served first by `next_part`'s reverse scan while keeping active playback strictly ahead).
    pub(crate) fn prioritize(&mut self, target: &DownloadTarget) {
        self.drop_closed();
        let Some(at) = self
            .jobs
            .iter()
            .position(|job| job.target.is_same_document(target))
        else {
            return;
        };
        if self.jobs[at].reader == PartsFor::Playback {
            return;
        }
        let playback_start = self
            .jobs
            .iter()
            .position(|job| job.reader == PartsFor::Playback)
            .unwrap_or(self.jobs.len());
        if at + 1 < playback_start {
            self.jobs[at..playback_start].rotate_left(1);
        }
    }

    /// The next job that needs a new file reference, with the target that lost it.
    pub(crate) fn next_expired(&mut self) -> Option<(u64, &DownloadTarget)> {
        let job = self
            .jobs
            .iter_mut()
            .find(|job| job.reference == Reference::Expired)?;
        job.reference = Reference::Asked;
        Some((job.id, &job.target))
    }

    /// Goes on with the job `id` after its message came with a new file reference.
    pub(crate) fn renew(&mut self, id: u64, target: DownloadTarget) {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return;
        };
        if let Some(renewed) = job.target.renewed_file(target) {
            job.target = renewed;
            job.reference = Reference::Valid;
        } else {
            job.demand.fail("the message has another file now");
        }
    }

    /// Drops the jobs that failed or that nobody needs any more.
    pub(crate) fn drop_closed(&mut self) {
        self.jobs.retain(|job| job.demand.is_open());
    }

    pub(crate) fn clear(&mut self) {
        for job in self.jobs.drain(..) {
            job.demand.fail("the account is closed");
        }
    }

    /// The data centers of this kind that a stream needs now.
    pub(crate) fn dcs(&self, source: PartSource, now_ms: u64) -> impl Iterator<Item = i16> {
        self.jobs
            .iter()
            .filter(move |job| job.source() == source && job.next_part(now_ms).is_some())
            .map(|job| job.dc_id)
    }

    pub(crate) fn next_request(
        &mut self,
        dc_id: i16,
        ids: &mut Ids,
        now_ms: u64,
    ) -> Option<OutboundDownloadPart> {
        let (job, part) = self.next_part(dc_id, PartSource::Storage, now_ms)?;
        let id = job.request(part, ids);
        Some(OutboundDownloadPart {
            job_id: id,
            dc_id,
            request: functions::upload::GetFile {
                precise: false,
                cdn_supported: true,
                location: job.target.to_location(),
                offset: offset_of(part),
                limit: DOWNLOAD_PART_BYTES,
            },
        })
    }

    pub(crate) fn next_cdn_request(
        &mut self,
        dc_id: i16,
        ids: &mut Ids,
        now_ms: u64,
    ) -> Option<OutboundCdnDownloadPart> {
        let (job, part) = self.next_part(dc_id, PartSource::Cdn, now_ms)?;
        let request = job
            .cdn
            .as_ref()?
            .route
            .request(offset_of(part), DOWNLOAD_PART_BYTES);
        Some(OutboundCdnDownloadPart {
            job_id: job.request(part, ids),
            dc_id,
            request,
        })
    }

    fn next_part(
        &mut self,
        dc_id: i16,
        source: PartSource,
        now_ms: u64,
    ) -> Option<(&mut StreamJob, u64)> {
        let on_the_way: usize = self
            .jobs
            .iter()
            .filter(|job| job.dc_id == dc_id)
            .map(|job| job.requests.len())
            .sum();
        if on_the_way >= MOST_REQUESTS_PER_DC {
            return None;
        }
        self.jobs
            .iter_mut()
            .rev()
            .filter(|job| job.dc_id == dc_id && job.source() == source)
            .find_map(|job| job.next_part(now_ms).map(|part| (job, part)))
    }

    pub(crate) fn next_home_request(&mut self) -> Option<CdnHomeRequest> {
        self.jobs.iter_mut().find_map(|job| {
            let cdn = job.cdn.as_mut().filter(|cdn| !cdn.asked)?;
            let file_token = cdn.route.file_token.clone();
            let request = match cdn.question.as_ref()? {
                Question::Hashes(offset) => CdnHomeRequest::GetHashes {
                    job_id: job.id,
                    request: functions::upload::GetCdnFileHashes {
                        file_token,
                        offset: *offset,
                    },
                },
                Question::Reupload(token) => CdnHomeRequest::Reupload {
                    job_id: job.id,
                    request: functions::upload::ReuploadCdnFile {
                        file_token,
                        request_token: token.clone(),
                    },
                },
            };
            cdn.asked = true;
            Some(request)
        })
    }

    /// Takes the answer to a request of a stream. It gives an answer to other requests back.
    pub(crate) fn on_part(
        &mut self,
        request: u64,
        file: enums::upload::File,
    ) -> Option<enums::upload::File> {
        let Some((job, part)) = self.answered(request) else {
            return Some(file);
        };
        match file {
            enums::upload::File::File(chunk) => job.deliver(part, chunk.bytes),
            enums::upload::File::CdnRedirect(redirect) => {
                job.reset_rate();
                // The other requests that wait for this data center get the same redirect.
                job.requests.clear();
                match CdnRoute::from_redirect(*redirect) {
                    Ok(route) => {
                        job.dc_id = route.dc_id;
                        job.cdn = Some(CdnFile {
                            route,
                            unproven: BTreeMap::new(),
                            question: None,
                            asked: false,
                            reuploads: 0,
                        });
                    }
                    Err(reason) => job.demand.fail(reason),
                }
            }
        }
        None
    }

    /// Takes the answer of a CDN data center like [`Self::on_part`].
    pub(crate) fn on_cdn_part(
        &mut self,
        request: u64,
        file: enums::upload::CdnFile,
    ) -> Option<enums::upload::CdnFile> {
        let Some((job, part)) = self.answered(request) else {
            return Some(file);
        };
        let Some(cdn) = &mut job.cdn else {
            return None;
        };
        match file {
            enums::upload::CdnFile::ReuploadNeeded(needed) => {
                cdn.reuploads += 1;
                if cdn.reuploads > MOST_RETRIES {
                    job.demand.fail("the CDN data center lost the file");
                } else if cdn.question.is_none() {
                    cdn.ask(Question::Reupload(needed.request_token));
                }
            }
            enums::upload::CdnFile::CdnFile(mut chunk) => {
                cdn.reuploads = 0;
                match cdn.route.decrypt(offset_of(part), &mut chunk.bytes) {
                    Ok(()) => {
                        cdn.unproven.insert(part, chunk.bytes);
                        job.prove(None);
                    }
                    Err(reason) => job.demand.fail(reason),
                }
            }
        }
        None
    }

    /// Takes new hashes for the job `id`. It returns them when no stream has that number.
    pub(crate) fn on_hashes(
        &mut self,
        id: u64,
        hashes: Vec<crangram_tl::api::types::FileHash>,
    ) -> Option<Vec<crangram_tl::api::types::FileHash>> {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return Some(hashes);
        };
        if let Some(cdn) = &mut job.cdn {
            cdn.route.add_hashes(hashes);
            cdn.asked = false;
            let asked_for = match cdn.question.take() {
                Some(Question::Hashes(offset)) => Some(offset),
                Some(Question::Reupload(_)) | None => None,
            };
            job.prove(asked_for);
        }
        None
    }

    /// Ends the stream behind a request or a job. It returns whether there is one.
    pub(crate) fn fail(&mut self, id: u64, reason: &str) -> bool {
        let job = self
            .jobs
            .iter()
            .find(|job| job.id == id || job.requests.iter().any(|request| request.id == id));
        if let Some(job) = job {
            job.demand.fail(reason);
        }
        job.is_some()
    }

    pub(crate) fn fail_cdn(&self, dc_id: i16, reason: &str) {
        for job in &self.jobs {
            if job.dc_id == dc_id && job.cdn.is_some() {
                job.demand.fail(reason);
            }
        }
    }

    /// Handles an error of a request. It returns the data center that has the file now.
    pub(crate) fn on_error(
        &mut self,
        request: u64,
        error: &RpcErrorInfo,
        now_ms: u64,
    ) -> Option<i16> {
        let (job, _) = self.answered(request)?;
        job.reset_rate();
        if let Some(dc) = error.migrate_dc() {
            job.requests.clear();
            job.dc_id = dc.bare_id();
            return Some(job.dc_id);
        }
        if let Some(seconds) = error.flood_wait_secs() {
            job.wait_until_ms = Some(now_ms.saturating_add(u64::from(seconds) * 1_000));
        } else if (error.code >= 500 || error.code < 0) && job.retries < MOST_RETRIES {
            job.retries += 1;
            job.wait_until_ms = Some(now_ms.saturating_add(RETRY_AFTER_MS));
        } else if error.message.starts_with(EXPIRED_REFERENCE) && job.retries < MOST_RETRIES {
            job.retries += 1;
            job.requests.clear();
            job.reference = Reference::Expired;
        } else {
            job.demand.fail(&error.message);
        }
        None
    }

    /// Asks again for each part that a lost link to `dc_id` owed.
    pub(crate) fn reset_dc(&mut self, dc_id: i16) {
        for job in &mut self.jobs {
            if job.dc_id == dc_id {
                job.reset_rate();
                job.requests.clear();
            }
        }
    }

    /// Asks the home data center again after its link was lost.
    pub(crate) fn reset_home(&mut self) {
        for job in &mut self.jobs {
            if let Some(cdn) = &mut job.cdn {
                cdn.asked = false;
            }
            if job.reference == Reference::Asked {
                job.reference = Reference::Expired;
            }
        }
    }

    fn answered(&mut self, request: u64) -> Option<(&mut StreamJob, u64)> {
        self.jobs.iter_mut().find_map(|job| {
            let at = job.requests.iter().position(|sent| sent.id == request)?;
            let part = job.requests.swap_remove(at).part;
            Some((job, part))
        })
    }
}

impl StreamJob {
    fn source(&self) -> PartSource {
        if self.cdn.is_some() {
            PartSource::Cdn
        } else {
            PartSource::Storage
        }
    }

    fn next_part(&self, now_ms: u64) -> Option<u64> {
        let waits = self.wait_until_ms.is_some_and(|at| now_ms < at)
            || self.reference != Reference::Valid
            || self.cdn.as_ref().is_some_and(|cdn| cdn.question.is_some());
        if waits {
            return None;
        }
        self.demand.next_part(|part| {
            self.requests.iter().any(|request| request.part == part)
                || self
                    .cdn
                    .as_ref()
                    .is_some_and(|cdn| cdn.unproven.contains_key(&part))
        })
    }

    fn reset_rate(&mut self) {
        if let Some(rate) = &mut self.rate {
            rate.reset();
        }
    }

    fn request(&mut self, part: u64, ids: &mut Ids) -> u64 {
        let id = ids.next();
        self.requests.push(Request { id, part });
        if let Some(rate) = &mut self.rate {
            rate.requested(self.requests.len());
        }
        id
    }

    fn deliver(&mut self, part: u64, bytes: Vec<u8>) {
        let size = bytes.len();
        match self.demand.deliver(part, bytes) {
            Ok(()) => {
                self.retries = 0;
                if let Some(rate) = &mut self.rate {
                    rate.delivered(size, self.requests.len());
                }
            }
            Err(error) => self.demand.fail(error.to_string()),
        }
    }

    // `asked_for` is the offset of the hashes that the home data center just answered.
    fn prove(&mut self, asked_for: Option<i64>) {
        let (Some(cdn), Some(size)) = (&mut self.cdn, self.demand.size()) else {
            return;
        };
        let mut proven = Vec::new();
        for (&part, bytes) in &cdn.unproven {
            match cdn.route.prove(offset_of(part), bytes, size) {
                Proof::Proven => proven.push(part),
                Proof::NeedsHash(offset) if asked_for != Some(offset) => {
                    if cdn.question.is_none() {
                        cdn.question = Some(Question::Hashes(offset));
                    }
                }
                Proof::NeedsHash(_) | Proof::Wrong => {
                    self.demand.fail("a hash of the file does not match");
                    return;
                }
            }
        }
        let proven: Vec<_> = proven
            .into_iter()
            .filter_map(|part| Some((part, cdn.unproven.remove(&part)?)))
            .collect();
        for (part, bytes) in proven {
            self.deliver(part, bytes);
        }
    }
}

impl CdnFile {
    fn ask(&mut self, question: Question) {
        self.question = Some(question);
        self.asked = false;
    }
}

fn offset_of(part: u64) -> i64 {
    i64::try_from(part * PART_BYTES).unwrap_or(i64::MAX)
}

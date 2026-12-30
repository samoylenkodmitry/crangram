//! Build Telegram animation uploads from the video track alone.

use std::io::Cursor;

use mp4_track::{Codec, Mp4Reader, Mp4Writer, SampleInput, TrackConfig, TrackKind, WriterConfig};

use crate::{
    media::MAX_FILE_BYTES,
    media_editor::{MediaEditError, ProcessedMedia},
};

pub(crate) fn prepare(source: &[u8], name: &str) -> Result<ProcessedMedia, MediaEditError> {
    use MediaEditError::UnsupportedAnimation;

    let input = Mp4Reader::open(Cursor::new(source)).map_err(|_| UnsupportedAnimation)?;
    let track = input
        .tracks()
        .iter()
        .find(|t| t.kind == TrackKind::Video && t.enabled)
        .ok_or(UnsupportedAnimation)?;
    if input.is_fragmented()
        || !matches!(track.codec, Codec::H264 { .. })
        || track.width < 1.0
        || track.height < 1.0
        || track.sample_count == 0
        || track.timescale == 0
        || track.duration == 0
    {
        return Err(UnsupportedAnimation);
    }

    // A playback flag leaves the original audio accessible in the downloaded file.
    // Copy only encoded video samples into a new container. Preserve the edit timescale.
    let mut output = Mp4Writer::new(
        Cursor::new(Vec::new()),
        WriterConfig {
            movie_timescale: input.movie_timescale(),
            ..WriterConfig::default()
        },
    )
    .map_err(|_| UnsupportedAnimation)?;
    let id = output
        .add_track(TrackConfig {
            kind: TrackKind::Video,
            timescale: track.timescale,
            language: track.language.clone(),
            handler_name: String::new(),
            codec: track.codec.clone(),
            width: track.width,
            height: track.height,
            edit_list: track.edit_list.clone(),
        })
        .map_err(|_| UnsupportedAnimation)?;

    let mut budget = MAX_FILE_BYTES;
    for sample in input.samples(track.id).map_err(|_| UnsupportedAnimation)? {
        let start = usize::try_from(sample.offset).map_err(|_| UnsupportedAnimation)?;
        let size = sample.size as usize;
        budget = budget.checked_sub(size).ok_or(MediaEditError::TooLarge)?;
        let data = source
            .get(start..start.saturating_add(size))
            .ok_or(UnsupportedAnimation)?;
        output
            .write_sample(
                id,
                &SampleInput {
                    data,
                    duration: sample.duration,
                    cts_offset: sample
                        .cts_offset
                        .try_into()
                        .map_err(|_| UnsupportedAnimation)?,
                    is_sync: sample.is_sync,
                },
            )
            .map_err(|_| UnsupportedAnimation)?;
    }
    let bytes = output
        .finish()
        .map_err(|_| UnsupportedAnimation)?
        .into_inner();
    if bytes.len() > MAX_FILE_BYTES {
        return Err(MediaEditError::TooLarge);
    }
    let base = name.rsplit_once('.').map_or(name, |(base, _)| base);
    Ok(ProcessedMedia {
        animation_duration: Some(input.duration()),
        bytes,
        file_name: format!("{base}.mp4"),
        mime_type: "video/mp4".to_owned(),
        width: track.width as u32,
        height: track.height as u32,
    })
}

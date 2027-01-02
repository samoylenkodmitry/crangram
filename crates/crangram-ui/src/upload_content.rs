//! Use the upload queue limit even for providers that cannot report the total size.
pub(crate) async fn read(
    handle: cranpose_services::ContentHandle,
    too_large: &'static str,
    failed: &'static str,
) -> Result<Vec<u8>, &'static str> {
    read_while(handle, too_large, failed, || true).await
}

/// Stop requesting chunks as soon as the original recipient loses access.
pub(crate) async fn read_while(
    handle: cranpose_services::ContentHandle,
    too_large: &'static str,
    failed: &'static str,
    current: impl Fn() -> bool,
) -> Result<Vec<u8>, &'static str> {
    read_bounded(
        handle,
        crangram_client::media::MAX_FILE_BYTES,
        too_large,
        failed,
        current,
    )
    .await
}

/// Apply a smaller recipient-specific limit before a provider allocates the whole file.
pub(crate) async fn read_bounded(
    handle: cranpose_services::ContentHandle,
    limit: usize,
    too_large: &'static str,
    failed: &'static str,
    current: impl Fn() -> bool,
) -> Result<Vec<u8>, &'static str> {
    if handle.metadata().len.is_some_and(|len| len > limit as u64) {
        return Err(too_large);
    }
    let reader = handle.open().await.map_err(|_| failed)?;
    let mut bytes = Vec::new();
    while current() {
        let Some(chunk) = reader.read_chunk().await.map_err(|_| failed)? else {
            return Ok(bytes);
        };
        if chunk.len() > limit - bytes.len() {
            return Err(too_large);
        }
        bytes.extend_from_slice(&chunk);
    }
    Err(failed)
}

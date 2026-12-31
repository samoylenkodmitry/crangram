//! Use the upload queue limit even for providers that cannot report the total size.
pub(crate) async fn read(
    handle: cranpose_services::ContentHandle,
    too_large: &'static str,
    failed: &'static str,
) -> Result<Vec<u8>, &'static str> {
    let limit = crangram_client::media::MAX_FILE_BYTES;
    if handle.metadata().len.is_some_and(|len| len > limit as u64) {
        return Err(too_large);
    }
    let reader = handle.open().await.map_err(|_| failed)?;
    let mut bytes = Vec::new();
    while let Some(chunk) = reader.read_chunk().await.map_err(|_| failed)? {
        if chunk.len() > limit - bytes.len() {
            return Err(too_large);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

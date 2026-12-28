//! A message photo can appear in the conversation, an album or the gallery.

use crangram_client::{ChatId, SharedBytes};
use cranpose_services::ImageRequest;

use crate::widgets::content_image_key;

/// Requests the original photo. Cranpose's AsyncImage bounds the decode for
/// previews. The viewer can load this request directly at native resolution.
#[must_use]
pub fn photo_request(chat: ChatId, message_id: i64, bytes: &SharedBytes) -> ImageRequest {
    let prefix = format!("photo-{}-{message_id}", chat.stable_key());
    ImageRequest::bytes(content_image_key(&prefix, bytes), bytes.to_arc())
}

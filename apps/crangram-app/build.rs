//! Declares CranGram platform capabilities for Cranpose packaging and runtime services.

use cranpose_capabilities::{Use, declare};

fn main() {
    declare(&[
        Use::network(),
        Use::device_auth("Unlock CranGram with your device screen lock."),
        Use::microphone("Record voice messages and place Telegram voice and video calls."),
        Use::speech_recognition("Dictate search queries and messages using speech recognition."),
        Use::camera("Share live camera video during Telegram video calls."),
        Use::location("Share your current and live location in Telegram chats."),
        Use::contacts("Sync your device address book with your Telegram contacts."),
        Use::passkeys(),
        Use::call_ui(),
        Use::screen_capture(),
        Use::picture_in_picture(),
        Use::notifications(),
        Use::background(),
        Use::wearable(),
    ])
    .emit();
}

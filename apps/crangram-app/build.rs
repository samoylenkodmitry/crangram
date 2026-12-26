//! Declares CranGram platform capabilities for Cranpose packaging and runtime services.

use cranpose_capabilities::{Use, declare};

fn main() {
    declare(&[
        Use::network(),
        Use::microphone("Record voice messages and place Telegram voice and video calls."),
        Use::camera("Share live camera video during Telegram video calls."),
        Use::notifications(),
        Use::background(),
    ])
    .emit();
}

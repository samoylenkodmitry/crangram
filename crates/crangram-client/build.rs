//! Tracks optional compile-time Telegram API credentials for release builds.

fn main() {
    println!("cargo::rerun-if-env-changed=CRANGRAM_API_ID");
    println!("cargo::rerun-if-env-changed=CRANGRAM_API_HASH");
}

# Agent Notes for CranGram

CranGram is a pure-Rust Telegram client (MTProto 2.0, Cloud Chats, Secret Chats E2E, VoIP calls) built from scratch on [Cranpose](https://github.com/samoylenkodmitry/Cranpose) for Linux, macOS, iOS, Android, and CranOS.

## Core rules (copied from Cranpose)

- You are the repository's sole owner: take every change from root cause to pushed, CI-green, and merged. Never leave work on a local branch.
- Handle all platforms, always: Linux, macOS, iOS, Android, and CranOS (`target_os = "hermit", target_vendor = "cranos"` / `target_os = "zkvm"`).
- **Zero platform `#[cfg]` crutches in application code.** Every OS concern (TCP/UDP/DNS sockets, clock, entropy, durable blob storage, push tokens, notifications, audio input/output, clipboard, file/image pickers, share sheet, lifecycle, theme) lives inside Cranpose (`cranpose-services` / `cranpose-audio`). If a capability is missing, add it to Cranpose, merge it there, and update the pin here.
- Pure safe Rust only: zero `unsafe` (`unsafe_code = "deny"`), zero C/C++/FFI dependencies (no TDLib, OpenSSL, `ring`, `aws-lc-rs`, `libsqlite3-sys`, `libopus`).
- Do not write tests unless something is broken. Verify with clippy, formatting, ast-grep, and real cross-target builds/smoke runs.
- Check branch/status at start and completion. Never use `git reset`; preserve work with a stash when needed.
- Merge reviewed PRs straight into `main` without leaving stale worktrees. Use `GH_TOKEN=$(gh auth token --user samoylenkodmitry)` for GitHub CLI commands.

## Code rules (lints and ast-grep enforce the rest)

- KISS, DRY, SOLID; extract shared abstractions once logic repeats past ~10 lines.
- One concept per module, named after its main item; parent modules hold only `mod` and `pub use`.
- Types carry the rules: newtypes for IDs/units, enums for state/mode, `Option` for absence (never sentinels). Functions stay under 8 arguments.
- Never clone, copy, or allocate to satisfy the borrow checker; tighten borrows, use `mem::take`, split structs, or index into a `Vec`.
- Public API has no `Rc`, `RefCell`, or `Box` in signatures, no `get_` prefix, no `Manager`/`Helper`/`Util` names, and documents every public item. Private comments use `//` for intent only.
- `thiserror` in libraries, `anyhow` in applications. No `unwrap()`, `todo!()`, or `dbg!()`.
- Suppress lints with `#[expect(lint, reason = "...")]`, never bare `#[allow]`.
- Keep every hot path (rendering, audio callbacks, packet framing, TL decode) allocation-light and free of locks held across callbacks or I/O.
- Never commit Telegram credentials (`api_id`, `api_hash`, phone numbers, auth keys, sessions).
- Use `cargo add` / `cargo upgrade` for dependencies.

## Performance & protocol discipline

- `crangram-mtproto`, `crangram-secret`, and `crangram-voip` protocol cores are **sans-I/O**: no `tokio`, no `std::net`, no `std::thread::spawn`, no `std::fs`.
- Zeroize sensitive cryptographic material (auth keys, DH private exponents, secret chat keys, call keys, SRP intermediates) on drop.
- Validate all Diffie-Hellman parameters and `g_a`/`g_b` bounds strictly per Telegram's MTProto / Secret Chat / VoIP specifications.

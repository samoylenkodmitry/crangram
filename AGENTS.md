# Agent Notes for CranGram

CranGram is a pure-Rust Telegram client (MTProto 2.0, Cloud Chats, Secret Chats E2E, VoIP calls) built from scratch on [Cranpose](https://github.com/samoylenkodmitry/Cranpose) for Linux, macOS, Windows, iOS, Android, and CranOS.

## Core rules (aligned with Cranpose and cranpose-showcase)

- Use Cranpose and coroflow APIs or add the missing shared API upstream. Avoid hardcoded workarounds, sleeps and polling.
- The sole polling exception covers [Telegram’s required conference chain refresh](https://core.telegram.org/api/end-to-end/group-calls#subchains). Use coroflow only while joined. Refresh every second during key verification and every five seconds afterward. Cancel on leave or disconnect.
- You are the repository's sole owner: take every change from root cause to pushed, CI-green, and merged. Never leave work on a local branch.
- Handle all platforms, always: Linux, macOS, Windows, iOS, Android, and CranOS (`target_os = "hermit", target_vendor = "cranos"` / `target_os = "zkvm"`).
- **Zero platform `#[cfg]` crutches in application code.** Every OS concern (TCP/UDP/DNS sockets, clock, entropy, durable blob storage, push tokens, notifications, audio input/output, clipboard, file/image pickers, share sheet, lifecycle, theme) lives inside Cranpose (`cranpose-services` / `cranpose-audio`). If a capability is missing, add it to Cranpose, merge it there, and update the pin here.
- Pure safe Rust only: zero `unsafe` (`unsafe_code = "deny"`), zero C/C++/FFI dependencies (no TDLib, OpenSSL, `ring`, `aws-lc-rs`, `libsqlite3-sys`, `libopus`) in CranGram crates.
- No TDD or unit tests. Do not run tests for validation or as part of development. Only public integration tests or regressions for observed bugs are allowed. Keep them outside routine checks. Never repeat a build to check an edit.
- Agents may use the connected Samsung tablet through ADB and the signed-in Telegram account. Select the Samsung explicitly. Send only to Saved Messages or clearly identified test chats. Never write to another person, a public group or any other chat. Preserve existing data and drafts. Keep account data out of logs and PRs.
- Check branch/status at start and completion. Never use `git reset`; preserve work with a stash when needed.
- Merge reviewed PRs straight into `main` without leaving stale worktrees. Use `GH_TOKEN=$(gh auth token --user samoylenkodmitry)` for GitHub CLI commands.

## App architecture (ViewModels and Flows)

CranGram follows the Cranpose + `cranpose-showcase` layered architecture (`data` -> `presentation` -> UI) built on `coroflow`, `cranpose-coroflow`, and `cranpose-navigation`:

- **Data layer (`crates/crangram-client` and protocol crates):** Own MTProto, Secret Chats, VoIP, storage, and repositories exposing `StateFlow` / `SharedFlow`. Use `cranpose-services` and `cranpose-audio` for platform capabilities; do not import UI crates.
- **Presentation layer (`**/presentation/**/*.rs` and `**/presentation.rs`):** Keep business and screen logic in view models that own a `MainScope`, derive UI state with `state_in`, emit one-shot events via `SharedFlow`, and accept `on_*` intent methods. Presentation modules **never import any `cranpose*` crate** (enforced by `rules/ast-grep/presentation-imports-cranpose.yml`).
- **UI layer (`crates/crangram-ui` screens/components):** Build shared repositories and service handles once at the root with `rememberHandle(...)`. Scope screen view models to `NavHost` entries (`rememberNavController`). Wrap dialogs, bottom sheets, and standalone split panes outside `NavHost` in `ViewModelStoreOwner`. Resolve stateful child parts with keyed `viewModel(key, |scope| ...)`, passing an ID and handle instead of hoisting child state or threading callbacks. Route sibling events through a store-scoped bus view model (`SharedFlow`).
- **Flow collection and effects:** Collect persistent state flows with `collectAsStateWithLifecycle()` or `collectAsState()`. Observe UI text and snapshot inputs with `snapshotFlow` and `CollectFlow` for debounced search, drafts, or validation. Never poll a raw `Rc<RefCell<Service>>` inside a root composable `LaunchedEffect`.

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

## CI, packaging (`cranpose-build`), and releases

- **Local checks** use `just precommit` for formatting, architecture rules and locked manifests. Do not run builds, test suites, Clippy or target matrices for routine validation.
- **Build limit** is one minute total. Reuse an installed app or existing artifact first. When a build is necessary, use one incremental build of the requested target through `just build`. Stop at the minute limit. Do not retry or split a long build into multiple runs. Report the actual result.
- **GitHub CI** uses one source-only job with a two-minute limit. CI never runs tests or builds. A green check proves only that the source checks passed.
- **Cross-platform packaging (`cranpose-build`):** `apps/crangram-app/CranposeBuild.toml` configures app metadata, binary targets, and `ios/Info.plist` (`../../ios/Info.plist` relative to `apps/crangram-app`). `.github/workflows/cranpose-build.yml` calls `samoylenkodmitry/cranpose-build/.github/workflows/apple.yml@v0.7.5` for GitHub-hosted Apple builds (`cranpose-build build --platform ios --manifest-path apps/crangram-app/Cargo.toml --package crangram-app --on github`).
- **Tag-driven releases (`.github/workflows/release.yml`):** Pushing a `vX.Y.Z` tag on green `main` runs `scripts/verify-release-version.sh` to verify `[workspace.package]` `version` in `Cargo.toml` and `CFBundleShortVersionString` in `ios/Info.plist`, creates the GitHub Release, and attaches desktop archives (`linux-x86_64`, `macos-aarch64`, `windows-x86_64`) plus iOS bundles (unsigned `.ipa` and simulator `.app.zip`). Verify versions locally with `just verify-version vX.Y.Z`.

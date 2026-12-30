# CranGram

Pure-Rust Telegram client built from scratch on [Cranpose](https://github.com/samoylenkodmitry/Cranpose) for **Linux**, **macOS**, **Windows**, **iOS**, **Android**, and bare-metal **CranOS**.

- **Pure Rust, zero `unsafe`, zero C/FFI** — no TDLib, OpenSSL, `ring`, SQLite, or `libopus`.
- **Unified cross-platform runtime** — sockets, clock, entropy, durable blob storage, push notifications, biometrics/device lock, audio/camera, video playback, drag-and-drop, clipboard, and file/image pickers all run through `cranpose-services` with zero platform crutches in app code.
- **Complete protocol stack built from scratch**:
  - `crangram-tl` — build-time TL parser & codegen from official Telegram Layer 237 (`api.tl`, `mtproto.tl`, `end_to_end.md`).
  - `crangram-crypto` — AES-256-IGE/CTR, RSA-2048, Pollard's rho PQ factorization, 2048-bit DH safe-prime verification, MTProto 2.0 / E2E / VoIP KDFs, SRP-6a 2FA, 12×12 identicons & 333-emoji fingerprints, encrypted file crypto.
  - `crangram-mtproto` — sans-I/O MTProto 2.0 engine (Obfuscated2, abridged/intermediate/padded transports, auth key exchange, salt/session management, RPC multiplexing, multi-DC pool).
  - `crangram-secret` — Telegram Secret Chats (E2E DH handshake, layer negotiation, sequence ordering & gap recovery, PFS rekeying, self-destruct TTL timers, encrypted media).
  - `crangram-voip` — Telegram VoIP (signaling state machine, DH + 4-emoji verification, reflector/P2P UDP & WebRTC transport, jitter buffer, AEC/NS/AGC, pure-Rust Opus via `opus-pure`).
  - `crangram-client` — cooperative async client & ViewModel-ready state store over `cranpose-services`.
  - `crangram-ui` — adaptive Liquid Glass UI (split view on desktop/tablet/CranOS, stacked navigation on mobile).

## Screenshots

### Desktop (Dark & Light Liquid Glass)

<p align="center">
  <img src="docs/screenshots/desktop-split-view.png" alt="CranGram desktop dark Liquid Glass split view with folders, photo post, reactions, comments, and quoted reply" width="100%" />
</p>

<p align="center">
  <img src="docs/screenshots/desktop-light-view.png" alt="CranGram desktop light Liquid Glass split view with voice note waveform, transcription, and interactive poll" width="100%" />
</p>

### Mobile (Chat List, Rich Media & Secret Chat E2E Verification)

<p align="center">
  <img src="docs/screenshots/mobile-chats.png" alt="CranGram mobile Liquid Glass chat list with folders, typing indicator, drafts, and Secret Chat badges" width="31%" />
  &nbsp;
  <img src="docs/screenshots/mobile-chat-media.png" alt="CranGram mobile Liquid Glass conversation with photo, reactions, comments, quoted reply, and inline code" width="31%" />
  &nbsp;
  <img src="docs/screenshots/mobile-secret-chat.png" alt="CranGram mobile Secret Chat encryption key verification with 12x12 DH identicon, SHA-256 fingerprint, PFS rekey, and self-destruct timer" width="31%" />
</p>

## Feature Parity with Official Telegram Clients

CranGram targets complete parity with **free Telegram features** across all shipped platforms while intentionally excluding paid/monetized services. Detailed verification tracking lives in [issue #39](https://github.com/samoylenkodmitry/crangram/issues/39).

**Legend:** `✅` Implemented · `🟡` Partial / in progress · `➖` Paid / out of scope (free-only scope)

### Accounts, Security & Connectivity

| Feature | Official Telegram | CranGram | Notes |
| --- | :---: | :---: | --- |
| Phone, SMS, alternate code & email sign-in / registration | ✅ | ✅ | Includes ToS acceptance, resend eligibility, and age prompt |
| QR code login (`tg://login`) | ✅ | ✅ | Multi-DC export/import login token flow |
| Two-step verification (SRP-6a 2FA) & recovery | ✅ | ✅ | Create, change, recovery email, and password reset |
| Passkeys sign-in & management | ✅ | ✅ | Registration, 2-step delete, DC migration, and 2FA fallback |
| Multi-account switching (up to 3 free accounts) | ✅ | ✅ | Isolated per-account sessions/drafts/secrets/downloads/queues & independent sign-out |
| Local app lock & biometric / device auth | ✅ | ✅ | Idle timeout, notification redaction, and launch/resume lock |
| Privacy rules & per-peer exceptions | ✅ | ✅ | Phone, presence, calls, invites, profile photos, forwards, voice |
| Active sessions, login confirmation & connected websites | ✅ | ✅ | View devices, adjust session settings, terminate sessions/sites |
| Blocked users list & spam / message / peer reporting | ✅ | ✅ | Paginated block list and server-driven report reason tree |
| Phone number change, inactivity TTL & account deletion | ✅ | ✅ | Separate from logout with explicit confirmation & SRP 2FA |
| Proxy configuration & connection diagnostics | ✅ | ✅ | MTProxy/SOCKS5/HTTP config, diagnostics, and stale-access recovery |
| Account data export & message-history import | ✅ | ✅ | Progress tracking and cancellation |
| Secret Chats (E2E DH, identicon, PFS, TTL, encrypted media) | ✅ | ✅ | Restart/offline TTL cleanup, out-of-order buffering & `Resend` recovery |

### Messaging & Composer

| Feature | Official Telegram | CranGram | Notes |
| --- | :---: | :---: | --- |
| Cloud 1:1, group, supergroup & broadcast channel messaging | ✅ | ✅ | Real-time MTProto 2.0 updates, edit, delete, and viewport-accurate read receipts |
| Rich text formatting & entities | ✅ | ✅ | Bold, italic, underline, strike, inline/fenced code, spoiler, links, collapsible quotes, formatted dates |
| Mention (`@`) & emoji (`:`) autocomplete | ✅ | ✅ | Includes peer-backed mentions for users without public usernames |
| Replies & partial text quotes | ✅ | 🟡 | Local quotes & cross-chat incoming quote attribution/navigation shipped; outgoing cross-chat excerpt picker in progress |
| Multi-destination forwarding & multi-select | ✅ | ✅ | Comment, author/caption options, protected-content guards, and album grouping |
| Synced cloud drafts | ✅ | 🟡 | Text, topic drafts, formatted entity reconstruction & link-preview prefs synced; quoted-reply draft sync pending |
| Link preview controls | ✅ | ✅ | URL selection, size, above/below placement, and preview removal |
| Scheduled messages & "When online" queue | ✅ | 🟡 | Text/caption scheduling, queue edit, reschedule, send now & delete shipped; scheduled attachments & repeats pending |
| Silent messages & pinned messages list | ✅ | ✅ | Multi-pin list, jump, permission-aware unpin-all, and dismissal |
| Reactions, custom emoji & message effects | ✅ | ✅ | Chat allowed set, recent/default quick reaction, participant list, animated effects & interactive dice |
| Polls & quizzes | ✅ | ✅ | Create, vote, retract, voter list, results refresh, close, and quiz explanations |
| Collaborative checklists (`ToDo`) | ✅ | ✅ | Create, append items, toggle completion, and assignee display |
| View-once / one-time photo, voice & video messages | ✅ | ✅ | Playback expiry and restricted export/cache protection |
| Contact cards & location / live location sharing | ✅ | 🟡 | Contact cards, manual coordinates & live location expiry/stop/extend shipped; interactive map picker pending |
| Rich inline documents & editable inline buttons | ✅ | ✅ | `messages.getRichMessage` reader, Markdown rich send/edit, and button styles |
| Instant View articles & fact checks | ✅ | ✅ | Cached web page reader with anchor navigation, retry, and fact-check banners |
| Offline send / edit / upload recovery | ✅ | 🟡 | Disconnected text/media retry without duplicate `random_id`; full restart recovery of interrupted edits pending |
| Date-range history deletion & auto-delete timers | ✅ | ✅ | Revoke options and default history TTL tied to peer permissions |

### Media, Playback & Storage

| Feature | Official Telegram | CranGram | Notes |
| --- | :---: | :---: | --- |
| Fullscreen photo & video gallery | ✅ | ✅ | Swipeable album gallery with original-resolution pinch-zoom, pan & double-tap |
| Multi-photo / video album composer | ✅ | ✅ | Up to 10 items with preview, reordering, per-item Markdown captions, spoilers & silent send |
| Pre-send media editor | ✅ | ✅ | Pure-Rust PNG/RGBA crop presets, 90°/180°/270° rotation, drawing strokes, spoiler veil, quality & uncompressed file toggle |
| Streaming video player | ✅ | ✅ | Seek while downloading, rotation, captions (`CC`), quality presets, floating PiP mini-player & caption timestamp jumps |
| Persistent audio player & queue | ✅ | ✅ | Cross-chat audio bar, persistent queue, shuffle, repeat (`Off`/`All`/`One`), queue drawer & OS lock-screen controls |
| Voice recording & playback | ✅ | ✅ | Lock, pause/resume, local waveform preview & seek, discard/send, and `1x`/`1.5x`/`2x` speed |
| Circular round video notes & looping GIFs | ✅ | ✅ | Record/upload (`round_message`) and inline playback controls |
| Voice / video transcription & message translation | ✅ | ✅ | Eligibility handling, pending state, and language exclusions |
| Stickers & GIF catalog | ✅ | ✅ | Discovery, install/remove, favorites, recents, reorder, pack creation, keyword & category search |
| Download queue & storage management | ✅ | 🟡 | Pause/resume/cancel/retry, restart restore, per-chat storage breakdown, auto-download rules & data usage; auto-retention expiry pending |
| Desktop drag-and-drop & rich clipboard paste | ✅ | ✅ | Drop files or paste images/rich text straight into chats |

### Search, Folders, Profiles & Discovery

| Feature | Official Telegram | CranGram | Notes |
| --- | :---: | :---: | --- |
| In-chat search & calendar navigation | ✅ | ✅ | Keyword, media-type filters, full member-directory sender filter, date ranges & message-day calendar previews |
| Paginated global search & recent searches | ✅ | ✅ | Folder, date, media & chat-type filters, hashtag/cashtag/public post search, selective history clear |
| Unread mentions & unread reactions jumps | ✅ | ✅ | Direct jump & cross-device read sync |
| Saved Messages browser | ✅ | ✅ | Source-chat views, pinned sources, custom saved tags & tag search |
| Chat folders & shareable folder links | ✅ | ✅ | Create, edit, delete, reorder rules, and preview/join/update shared folders |
| Pinned dialog reorder, batch actions, archive & snooze | ✅ | ✅ | Batch archive/mute/mark-read/clear, configurable archive rules, timed snooze & archived mention alerts |
| Contact management & extended profiles | ✅ | ✅ | Add/rename/delete/opt-in sync, usernames, avatar/video history, birthday, personal channel, music, colors & common groups |
| Shared media drawer | ✅ | ✅ | Independent Photos, Videos, Files, Links, Audio, Voice, Video notes & GIFs tabs with date jump & paging |
| Deep links (`t.me/` / `tg://`) & top peers | ✅ | ✅ | Bot starts, share intents, proxies, stickers, stories, folders, calls, private invite previews & frequent peers |

### Groups, Forums, Channels, Calls, Bots & Stories

| Feature | Official Telegram | CranGram | Notes |
| --- | :---: | :---: | --- |
| Forum topics | ✅ | ✅ | Vertical topic list, `All messages` & `General`, create/rename/icon/pin/reorder/close/delete, topic links & per-topic schedules |
| Linked channel discussions & post comments | ✅ | ✅ | Full-featured comment thread pane, scoped thread search, original-post jump & link/unlink management |
| Group & channel administration | ✅ | ✅ | Identity, public handle, supergroup migration, content protection, member/admin search, moderation/bans/slow mode, invite links & join requests, admin log & antispam |
| Channel Direct Messages, stats, discovery & welcome posts | ✅ | ✅ | Monoforum inbox, free suggested posts, `send_as` identities, channel/group stats, similar channels, welcome/ephemeral group posts & free channel stories |
| 1:1 E2E voice & video calls | ✅ | ✅ | 4-emoji DH verification, call history & missed filter, post-call rating, audio output routing & UDP/ICE network handoff |
| Group calls & live broadcasts | ✅ | ✅ | Scheduled rooms, invite links, speaker/viewer mode, raise hand, host moderation, screen sharing, recording indicators & replay |
| Notifications & custom ringtones | ✅ | ✅ | Category & per-chat defaults, timed mutes, saved ringtone upload/select, exceptions & OS quick actions (inline reply, mark read, mute) |
| Bots, Mini Apps & games | ✅ | ✅ | Commands, menu buttons, reply/inline keyboards, callbacks, inline queries, Mini App launches/permissions, bot login, requested peers & scores |
| Stories | ✅ | ✅ | Story tray, viewer, replies, reactions, publish/edit, audience controls, archive, highlights & viewer lists |
| Localization & Liquid Glass customization | ✅ | ✅ | Language switching, plural rules, RTL bidi layout, Light/Dark Liquid Glass, backdrops, tints, per-chat wallpapers, text scaling & reduced motion |
| Telegram Premium, Stars, Wallet, Business, Ads & Paid AI | ✅ | ➖ | Paid / monetized surfaces are intentionally out of scope |

## Platforms & Releases

Pre-built signed releases are published on [GitHub Releases](https://github.com/samoylenkodmitry/crangram/releases):

- **macOS** (`aarch64`, Developer ID signed & notarized `.app`)
- **Linux** (`x86_64`)
- **Windows** (`x86_64`)
- **Android** (signed APKs for `arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86`)
- **iOS** (`.ipa` & simulator `.app`)
- **CranOS** (embedded natively in [samoylenkodmitry/cranos](https://github.com/samoylenkodmitry/cranos) with `--no-default-features`)

## Tooling

```sh
just fmt-check
just ast-grep
just clippy
just check-targets
```

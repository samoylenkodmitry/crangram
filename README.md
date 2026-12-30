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

## Detailed Feature Parity vs Official Telegram Clients

CranGram targets complete parity with **free Telegram features** across all shipped platforms while intentionally excluding paid/monetized services. The table below is audited directly against CranGram's current codebase so every partial or unimplemented detail is visible at a glance. Detailed verification tracking lives in [issue #39](https://github.com/samoylenkodmitry/crangram/issues/39).

**Legend:** `✅` Implemented end-to-end · `🟡` Partial (missing visual/media/hardware/edge details noted) · `❌` Not yet implemented · `➖` Paid / out of scope (free-only scope)

### 1. Authentication, Accounts & Security

| Feature | Official Telegram | CranGram | Status & Missing Details |
| --- | :---: | :---: | --- |
| Phone, SMS, alternate delivery & email code login | ✅ | ✅ | Resend eligibility, code cancellation, DC migration, email verification |
| New-account registration & ToS / age prompt | ✅ | ✅ | `auth.signUp` with server Terms of Service acceptance |
| QR login (display QR on new device) | ✅ | ✅ | Multi-DC `exportLoginToken` / `importLoginToken` with live expiry countdown |
| QR camera scanner (authorize another device) | ✅ | ❌ | No in-app camera QR scanner (`auth.acceptLoginToken`) yet |
| Two-step verification (SRP-6a 2FA) & recovery | ✅ | ✅ | Create/change cloud password, recovery email, forgotten-password reset |
| Passkeys sign-in & management | ✅ | 🟡 | Protocol RPCs (`account.getPasskeys`, register/delete, `auth.*PasskeyLogin` + DC migration + 2FA) work; uses manual credential fields instead of native OS WebAuthn / Apple / Android Credential Manager prompts |
| Multi-account switching (up to 3 free accounts) | ✅ | ✅ | Isolated per-account sessions, drafts, secrets, downloads, queues, recent searches & independent sign-out |
| Local passcode / biometric app lock | ✅ | 🟡 | Device auth (Face ID / Touch ID / biometrics), idle timeout & notification redaction implemented; custom app-only PIN code & OS app-switcher blur verification on physical phones still open |
| Privacy rules & per-peer exceptions | ✅ | ✅ | Phone number, last seen/online, calls, group/channel invites, profile photos, forwards, voice messages |
| Global privacy settings (auto-archive non-contacts) | ✅ | 🟡 | `archive_and_mute_new_noncontact_peers`, `keep_archived_unmuted`, `keep_archived_folders` supported; `hide_read_marks` / non-contact privacy toggles not exposed |
| Active sessions, login confirmation & device rules | ✅ | ✅ | View/terminate sessions, toggle secret-chat & call acceptance per device, confirm new logins |
| Connected websites (Telegram Login Widget) | ✅ | ✅ | List and disconnect authorized websites (`getWebAuthorizations` / `resetWebAuthorization`) |
| Blocked users & spam/message/peer reporting | ✅ | ✅ | Paginated block/unblock list and server-driven hierarchical report reason picker |
| Phone number change, inactivity TTL & account deletion | ✅ | ✅ | Change number, auto-delete inactivity period, immediate account deletion separate from logout with `"DELETE"` + SRP 2FA |
| Proxy support (MTProxy / SOCKS5 / HTTP) & diagnostics | ✅ | ✅ | Config, per-network rules, connection diagnostics & stale-access recovery |
| Telegram Passport (encrypted ID documents vault) | ✅ | ❌ | `account.getAllSecureValues` / `getAuthorizationForm` not implemented |
| Account data export & history import | ✅ | 🟡 | Takeout export session & history import with progress/cancellation implemented; Desktop-style browsable offline HTML/JSON archive exporter not built |

### 2. Secret Chats (End-to-End Encrypted)

| Feature | Official Telegram | CranGram | Status & Missing Details |
| --- | :---: | :---: | --- |
| 2048-bit DH key exchange & Layer 237 negotiation | ✅ | ✅ | Safe-prime checks, key fingerprint matching, active/discarded lifecycle |
| Visual 12×12 key identicon & SHA-256 hex fingerprint | ✅ | ✅ | Verification sheet with copyable fingerprint & emoji/identicon display |
| Perfect Forward Secrecy (PFS) automatic & manual rekey | ✅ | ✅ | Automatic rotation after 100 messages + manual "Rotate Key Now" |
| Self-destruct TTL timers & media purge | ✅ | ✅ | Survives process restarts and offline intervals; cleans up cached secret media blobs on expiry/delete/flush/discard |
| Out-of-order delivery & gap recovery | ✅ | ✅ | Bounded out-of-order buffering, `DecryptedMessageAction::Resend` gap requests & stale replay tolerance |
| Encrypted photos, videos, voice notes & files | ✅ | ✅ | `uploadEncryptedFile` / `sendEncryptedFile` with AES-256-IGE file encryption |
| Secret chat typing indicators & read receipts | ✅ | 🟡 | `readEncryptedHistory` / `setEncryptedTyping` wired; per-message read state & media-view countdown polish ongoing |
| Screenshot blocking (`FLAG_SECURE`) & screenshot alerts | ✅ | ❌ | Incoming screenshot service event is decoded, but OS screenshot blocking and outgoing `sendScreenshotNotification` are not wired |

### 3. Messaging, Formatting & Composer

| Feature | Official Telegram | CranGram | Status & Missing Details |
| --- | :---: | :---: | --- |
| 1:1, group, supergroup & channel text messaging | ✅ | ✅ | Real-time MTProto 2.0 updates, message editing, revoke/delete, viewport-accurate read receipts |
| Rich text formatting (Markdown & entity spans) | ✅ | ✅ | Bold, italic, underline, strikethrough, inline code, fenced code blocks, spoilers, links, mentions, hashtags, cashtags, formatted dates |
| Collapsible / expandable blockquotes | ✅ | ✅ | Decode, preserve through edits/sends, and expand/collapse toggle |
| Code block syntax highlighting & per-block Copy button | ✅ | ❌ | Fenced blocks render monospace, but lack per-language syntax coloring and a dedicated one-tap copy-code header |
| Text spoiler particle animation & tap-to-reveal | ✅ | 🟡 | Text spoilers render masked and reveal on tap; animated shimmering particle effect not implemented |
| Incoming media spoiler veil & tap-to-reveal | ✅ | 🟡 | Outgoing photo/album spoiler flag (`spoiler: true`) is supported; incoming received `MessageMediaPhoto/Document.spoiler` particle blur cover is not yet rendered |
| Mention (`@`) & emoji (`:`) autocomplete | ✅ | ✅ | Swipeable glass bar above keyboard, Unicode contact matching, peer-backed mentions for users without usernames |
| Replies & partial text quotes (same chat) | ✅ | ✅ | Exact UTF-16 selection quoting in chats & comments with protected-content checks |
| Cross-chat partial text quote replies | ✅ | 🟡 | Incoming cross-chat quote attribution, source verification & jump implemented; outgoing cross-chat excerpt recipient picker in progress |
| Forward to multiple chats & multi-select bulk actions | ✅ | ✅ | Multi-select Copy/Forward/Delete, forwarding comment, hide author/caption options & album grouping |
| Edit / replace media on an already-sent message | ✅ | ❌ | Text & caption edits work; replacing the attached photo/video/file of a sent message is not yet implemented |
| Synced cloud drafts | ✅ | 🟡 | Text drafts, topic drafts, formatted entity Markdown reconstruction & `no_webpage`/`invert_media` prefs sync across restarts; quoted-reply draft sync pending |
| Link preview controls | ✅ | 🟡 | URL selection, size, above/below placement & removal work; live interactive link-preview card inside the composer while typing is limited |
| Scheduled messages & "When online" queue | ✅ | 🟡 | Text/caption scheduling, queue viewer, edit, reschedule, send now & delete work; UTC picker (not local timezone), scheduled media attachments & creating recurring schedules not yet implemented |
| Silent messages (send without notification sound) | ✅ | ✅ | Toggleable in composer formatting/send controls |
| Pinned messages banner & pinned list | ✅ | ✅ | Multi-pin counter (`1 of N`), pinned list drawer, jump, permission-aware unpin-all & local dismissal |
| Group read-by list ("Seen by") | ✅ | ✅ | `messages.getMessageReadParticipants` list with clickable profiles |
| 1:1 exact message read timestamp (`getOutboxReadDate`) | ✅ | ❌ | Double-check read tick shown, but exact per-message read timestamp lookup in 1:1 chats is not implemented |
| Reactions & reaction participant lists | ✅ | 🟡 | Allowed chat reactions, default quick reaction, recent choices & who-reacted list work; animated reaction burst effect & double-tap bubble to react are not implemented |
| Message effects & interactive fullscreen emoji | ✅ | 🟡 | Effects picker loads Free/Premium effects and attaches `effect` on send, but displays raw `Effect #<id>` without human names/thumbnails and does not play Lottie/TGS fullscreen animations or single-emoji interactive bursts |
| Interactive dice (`🎲 🎯 🏀 ⚽ 🎳 🎰`) | ✅ | 🟡 | Sends and displays the server-rolled result card, but does not play the animated dice/slot-machine roll animation |
| Polls & quizzes | ✅ | ✅ | Create, vote, retract vote, voter list, results refresh, close poll, multiple-choice & quiz explanations |
| Collaborative checklists (`ToDo`) | ✅ | ✅ | Create, append items, toggle completion & show assignee/completer attribution |
| View-once / one-time photo, voice & video messages | ✅ | ✅ | One-time playback/view expiry and export/cache blocking |
| Contact cards & location / venue sharing | ✅ | 🟡 | Sends & displays contact cards, manual lat/lon pins & live location with expiry/stop/extend; no embedded interactive map renderer, drag-pin picker, background GPS updates, nearby venue search, or proximity alerts |
| Rich inline documents & editable inline buttons | ✅ | ✅ | `messages.getRichMessage` reader, Markdown rich send/edit & styled inline buttons |
| Instant View article reader & fact checks | ✅ | ✅ | Cached web pages with anchor navigation & retry, plus fact-check banners with on-demand refresh |
| Offline send / edit / upload queue recovery | ✅ | 🟡 | Disconnected text/media retries reuse `random_id` without duplicates and protect unsent files during cache cleanup; full restart recovery of unconfirmed requests, interrupted edits & expired upload handles still open |
| Date-range history deletion & auto-delete timers | ✅ | ✅ | Delete by date range, permission-aware revoke & per-chat/default auto-delete TTL |

### 4. Stickers, GIFs & Custom Emoji

| Feature | Official Telegram | CranGram | Status & Missing Details |
| --- | :---: | :---: | --- |
| Static WebP / PNG stickers | ✅ | ✅ | Inline display, installed packs, favorites, recents, pack discovery, install/remove, reorder & pack creation |
| Animated vector stickers (`.tgs` Lottie) | ✅ | ❌ | No Lottie/TGS renderer yet; falls back to static alt emoji / thumbnail |
| Video stickers (`.webm` VP9 alpha) | ✅ | ❌ | No inline transparent WebM sticker renderer yet; falls back to static alt emoji / thumbnail |
| Custom emoji packs & inline animated custom emoji | ✅ | 🟡 | Pack search/install and `custom_emoji_id` tracking work, but inline text & reaction pills render Unicode alt emoji instead of custom/animated glyphs |
| Built-in sticker maker (photo cutout / outline) | ✅ | ❌ | Pack creation from existing files exists; no in-app background-removal cutout sticker editor |
| Saved GIFs & inline GIF playback | ✅ | 🟡 | Saved GIF tab, search & full-screen playback work; uncached inline GIFs in chat show an empty placeholder box with `GIF`/`Save` instead of blurred thumbnail + streaming auto-loop preview |
| Emoji & sticker keyword/category suggestions | ✅ | ✅ | Search by keyword, language, and category |

### 5. Media, Playback, Camera & Storage

| Feature | Official Telegram | CranGram | Status & Missing Details |
| --- | :---: | :---: | --- |
| Fullscreen swipeable photo & video gallery | ✅ | ✅ | Swipe navigation, original-resolution pinch-zoom, pan, double-tap zoom & filmstrip |
| Multi-photo / video album composer & mosaic display | ✅ | ✅ | Up to 10 items, preview, reorder, per-item Markdown captions, spoilers, caption above/below & silent send |
| Pre-send photo editor | ✅ | 🟡 | Pure-Rust PNG/RGBA crop presets, 90°/180°/270° rotation, freehand drawing, spoiler flag, quality scaling & uncompressed file toggle; missing freeform crop handles, color/contrast/exposure/blur adjustments, text/sticker/arrow overlays |
| Pre-send video editor (trim, compress, mute, cover) | ✅ | ❌ | Videos send as-is without trimming, mute-to-GIF toggle, resolution/bitrate transcoding, overlays, or cover-frame selection |
| Streaming video player & controls | ✅ | 🟡 | Progressive streaming while downloading, rotation, `CC` toggle, quality presets, in-app floating PiP & caption timestamp jump; missing Telegram multi-bitrate HLS switching, ±10s double-tap seek, scrub frame previews, video pinch-zoom, OS background PiP & AirPlay/Chromecast |
| Persistent cross-chat audio player & queue | ✅ | 🟡 | Cross-chat audio bar, persistent queue, shuffle, repeat (`Off`/`All`/`One`), queue drawer & lock-screen metadata/commands; narrow-screen compact Prev/Next/Queue bar polish & physical phone background audio testing still open |
| Voice note recording & playback | ✅ | ✅ | Hands-free lock, pause/resume, local waveform preview & seek, discard/send & `1x`/`1.5x`/`2x` playback speed |
| Circular round video notes | ✅ | 🟡 | Upload (`round_message: true`) and inline circular playback controls work; no live press-and-hold in-app camera capture with front/rear flip |
| Voice & video transcription (`transcribeAudio`) | ✅ | ✅ | On-demand transcription, pending state & free-tier eligibility handling |
| Message & chat translation | ✅ | 🟡 | Per-message/caption translation, language exclusions & `TogglePeerTranslations` RPC exist; no automatic live-translating top-of-chat bar (note: auto-translate whole chat is Premium on official Telegram) |
| Download queue & resumable transfers | ✅ | 🟡 | Pause/resume/cancel/retry, Pause/Resume all, restart restoration & source verification implemented; physical device restart verification open |
| Storage usage, auto-download rules & cache retention | ✅ | 🟡 | Per-chat storage breakdown, shared/unsent file protection, per-network auto-download rules & data usage stats; automatic time-based/size-cap cache expiry eviction not yet implemented |
| Large file support (up to 2 GB free) | ✅ | ✅ | Chunked `saveBigFilePart` / `getFile` & CDN hash verification |
| Desktop drag-and-drop & rich clipboard paste | ✅ | ✅ | Drop files or paste images/rich text directly into chats |

### 6. Chat List, Search, Folders, Profiles & Navigation UX

| Feature | Official Telegram | CranGram | Status & Missing Details |
| --- | :---: | :---: | --- |
| Chat list media mini-thumbnails | ✅ | ❌ | Shows text preview (`Photo`, `Video`, `GIF`) without tiny inline media thumbnails |
| Chat folders & swipeable folder pager | ✅ | ✅ | Create, edit, delete, reorder folder rules, unread folder badges & horizontal swipe between folders |
| Shareable folder invite links (`chatlists`) | ✅ | ✅ | Preview, join, sync updates & leave shared folders |
| Pinned dialog reorder & batch chat actions | ✅ | ✅ | Reorder pins; batch archive, mute, mark read/unread, clear |
| Archive folder, configurable rules & snooze timers | ✅ | ✅ | Archive/unarchive, timed snooze & archived mention highlights |
| Mobile chat-list swipe gestures & pull-to-archive | ✅ | ❌ | No swipe-left/right quick actions on chat rows (Archive/Mute/Pin/Delete/Read) and no pull-down-to-archive gesture |
| In-chat swipe-to-reply & double-tap-to-react | ✅ | ❌ | Reply and react require tapping the message action menu / reaction pills |
| Long-press chat row to peek/preview without reading | ✅ | ❌ | Not implemented |
| In-chat search (keyword, media, sender, date, calendar) | ✅ | ✅ | Media type filters, full member-directory sender filter, date ranges & calendar message-day previews |
| Paginated global search & recent searches | ✅ | ✅ | Folder/date/media/chat-type filters, hashtag/cashtag/public post search & selective clear |
| Unread mentions (`@`) & unread reactions (`❤️`) jumps | ✅ | ✅ | Direct jump navigation & read-state sync |
| Saved Messages browser (sources, pins, tags) | ✅ | ✅ | Group by source chat, pin sources, custom saved reaction tags & tag search |
| Top / frequent peers bar | ✅ | 🟡 | Synced frequent peers with clear & opt-out works; bar overlap/spacing polish on mobile chat list in progress |
| Contact management & address-book sync | ✅ | 🟡 | Add, rename, delete, opt-in import & delete synced contacts implemented; automatic OS contact-book watcher not wired |
| Extended user/group/channel profiles | ✅ | 🟡 | Bio, `@username`, phone, avatar/video history, birthday, personal channel, saved music, profile colors, groups in common & contact-specific photos; narrow-screen action bar label wrapping polish open |
| Shared media drawer (Photos/Videos/Files/Links/Audio/Voice/GIFs) | ✅ | ✅ | Independent tabs, date jump, multi-select & paging |
| Deep links (`t.me/` & `tg://`) & private invite previews | ✅ | ✅ | Users, messages, topics, bots, share intents, proxies, stickers, stories, folders, calls & invite previews |
| Search voice dictation & full screen-reader audit | ✅ | ❌ | Voice dictation in search (`D11`) and physical screen-reader verification (`X03`) not yet completed |

### 7. Groups, Forums & Channels

| Feature | Official Telegram | CranGram | Status & Missing Details |
| --- | :---: | :---: | --- |
| Forum topics (view, manage & per-topic actions) | ✅ | ✅ | Vertical topic list, `All messages` & `General`, create/rename/icon/pin/reorder/close/delete, topic links & per-topic schedules/mutes |
| Linked channel discussions & post comments | ✅ | ✅ | Full-featured comment thread pane, scoped thread search, jump to original post & link/unlink discussion group |
| Group/channel identity, settings & supergroup upgrade | ✅ | ✅ | Title, description, avatar, public username, pre-history visibility, signatures, content protection & migration |
| Member & admin directory, moderation & bans | ✅ | 🟡 | Paginated search, invite/remove, admin rights, granular default permissions, bans, slow mode & custom titles; non-editable target guard polish tracked in `#39` |
| Invite links (expiry, limits, approval) & join requests | ✅ | 🟡 | Create/edit/revoke links and approve/decline join requests; pagination past first 50 items tracked in `#39` |
| Admin event log & anti-spam settings | ✅ | ✅ | Event log viewer, anti-spam toggle, false-positive reports & restrictions list |
| Channel Direct Messages (monoforum) & free suggested posts | ✅ | ✅ | Monoforum inbox, free suggested post approval (paid Stars/TON refused), `send_as` posting identities & free inbox toggle |
| Channel & group statistics | ✅ | ✅ | Broadcast/megagroup stats, public forwards, reach & notification metrics |
| Similar channels & Telegram Communities | ✅ | ✅ | Recommendations, community membership & linked community navigation |
| Group welcome messages & temporary ephemeral posts | ✅ | ✅ | Welcome message editor/list, ephemeral group posts & interactive inline buttons |
| Broadcast channel stories (free) | ✅ | ✅ | Admin-gated channel story publishing & read-only boost level/link status |

### 8. Voice Calls, Video Calls & Live Broadcasts

| Feature | Official Telegram | CranGram | Status & Missing Details |
| --- | :---: | :---: | --- |
| 1:1 E2E voice & video calls | ✅ | 🟡 | Pure-Rust DH + 4-emoji fingerprint, pure-Rust Opus + AEC/NS/AGC, WebRTC/reflector UDP & camera video work; missing 1:1 screen sharing, virtual backgrounds/blur, and verified Bluetooth HFP/headset routing |
| 1:1 call history, missed filter, rating & handoff | ✅ | ✅ | Paginated call log, All/Missed filter, post-call quality rating, explicit-consent debug upload, audio route selector & UDP/ICE handoff |
| Native OS call integration (iOS CallKit / Android Telecom) | ✅ | ❌ | No CallKit lock-screen call UI or Android ConnectionService yet |
| Group voice/video calls & host moderation | ✅ | 🟡 | Full MTProto signaling plane works (create, schedule, join/leave, participants, raise hand, mute/volume/kick, invite links, screen-share & recording toggles), **but live multi-party WebRTC SFU audio/video/screen-capture media streaming is not yet wired** |
| Live broadcasts / RTMP livestreams | ✅ | 🟡 | Broadcast signaling, viewer join, recording indicator & stream channel metadata work, **but live RTMP/HLS video playback & live broadcast chat overlay are not yet wired** |
| Shareable E2E conference call links (no group needed) | ✅ | ❌ | `phone.createConferenceCall` standalone links not yet implemented |

### 9. Bots, Mini Apps & Stories

| Feature | Official Telegram | CranGram | Status & Missing Details |
| --- | :---: | :---: | --- |
| Bot commands, menu buttons, keyboards & callbacks | ✅ | ✅ | Command discovery, reply keyboards, inline callback buttons, bot start params & inline queries |
| Bot login confirmation, requested peers & games | ✅ | ✅ | `urlAuth` login confirmation, requested peer picker & game high-score sharing |
| Telegram Mini Apps (Web Apps) | ✅ | 🟡 | Launch RPCs (`requestWebView` / `requestMainWebView`), attachment menu, permission prompts & close confirmation work, **but opens the verified HTTPS URL in the external system browser** — no embedded in-app WebView, `window.Telegram.WebApp` JS bridge, fullscreen Mini App bar, or Home Screen shortcuts yet |
| Personal Stories (tray, viewer, publish, highlights) | ✅ | 🟡 | Story tray, fullscreen viewer, replies, reactions, read/mute/report, audience/expiry, archive, highlights, viewer lists & file-based publishing work; **missing live in-app / dual-camera capture, story editor overlays (stickers, text, polls, links, location, music), live stories & story albums** |

### 10. Notifications, Customization & Native OS Integration

| Feature | Official Telegram | CranGram | Status & Missing Details |
| --- | :---: | :---: | --- |
| Category & per-chat notification settings & ringtones | ✅ | 🟡 | Private/group/channel/story defaults, timed mutes, custom saved ringtone upload/selection, exceptions & OS quick actions (`InlineReply`, `MarkRead`, `Mute`) wired; physical device OS notification delivery checks still open |
| Background push wakeup when app is terminated | ✅ | ❌ | Registers push tokens via `account.registerDevice`, but lacks native iOS APNs Notification Service Extension decryption, Android FCM background service & Linux UnifiedPush daemon |
| Themes, Liquid Glass, wallpapers & accessibility scaling | ✅ | ✅ | Dark/Light Liquid Glass, 7+ backdrops/tints, per-chat wallpapers, accent themes, text scaling & reduced motion/transparency |
| Localization, plurals & RTL bidirectional layout | ✅ | ✅ | Language switching, plural rules, locale-aware dates, bidi layout & glyph fallback |
| Native OS Share Sheet / Share Extension | ✅ | ❌ | Cannot yet share content from external iOS/Android/macOS apps directly into CranGram |
| Desktop system tray / menu bar icon & app icon badges | ✅ | ❌ | No system tray minimize-to-tray or Dock/launcher unread badge counters yet |
| Multiple desktop windows | ✅ | ❌ | Single-window split view only; cannot pop out individual chats into separate windows |
| Smartwatch companion apps (Apple Watch / Wear OS) | ✅ | ❌ | Not implemented |

### 11. Paid & Monetized Telegram Features (Intentionally Out of Scope)

CranGram focuses strictly on **free Telegram features** and refuses/excludes paid purchase flows:

| Feature | Official Telegram | CranGram | Notes |
| --- | :---: | :---: | --- |
| Telegram Premium (subscriptions, 4 GB uploads, 4+ accounts, custom emoji status, no ads, real-time chat translate) | ✅ | ➖ | Intentionally excluded (free-only scope) |
| Telegram Stars (balances, top-ups, paid media, paid messages, paid reactions, Star subscriptions, creator revenue) | ✅ | ➖ | Paid Stars/TON prompts are refused honestly |
| Star Gifts, Collectible Gifts, Auctions, Marketplace & Giveaways | ✅ | ➖ | Paid gifting, giveaways & boosts purchase excluded (read-only boost level shown) |
| Payments & Checkout (bot invoices, shipping, saved cards, receipts, refunds) | ✅ | ➖ | Intentionally excluded |
| Telegram Business (work hours, location, quick replies, away/greeting messages, business links & chatbots) | ✅ | ➖ | Intentionally excluded |
| Sponsored Messages / Channel Ads | ✅ | ➖ | Intentionally excluded |
| TON Wallet, Fragment Collectibles & TON Connect | ✅ | ➖ | Intentionally excluded |
| AI-Assisted Compose, Tone Rewriting, Cocoon AI Summaries & Age Verification | ✅ | ➖ | Out of scope |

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

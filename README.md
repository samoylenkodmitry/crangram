



https://github.com/user-attachments/assets/ee09a903-e1b6-4353-bbc3-46ce6cd7ecd6





# CranGram

Pure-Rust Telegram client built from scratch on [Cranpose](https://github.com/samoylenkodmitry/Cranpose) for **Linux**, **macOS**, **Windows**, **iOS**, **Android**, and bare-metal **CranOS**.

- **Pure Rust, zero `unsafe`, zero C/FFI** — no TDLib, OpenSSL, `ring`, SQLite, or `libopus`.
- **Unified cross-platform runtime** — sockets, clock, entropy, durable blob storage, push notifications, biometrics/device lock, audio/camera, video playback, drag-and-drop, clipboard, and file/image pickers all run through `cranpose-services` with zero platform crutches in app code.
- **Protocol and application crates**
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

CranGram tracks **808 individual behaviors** across **41 areas**. [Issue #39](https://github.com/samoylenkodmitry/crangram/issues/39) groups them into larger tasks. The issue has separate acceptance checks for devices and Telegram accounts. A task can span several tables.

The comparison uses [Telegram’s release notes](https://telegram.org/blog) through August 25, 2026 and the linked [API guides](https://core.telegram.org/api). The evidence covers the behavior described in each row. Telegram can vary features by platform, account and region.

**Changes since [v0.1.25](https://github.com/samoylenkodmitry/crangram/tree/v0.1.25)**

- [#191–#193](https://github.com/samoylenkodmitry/crangram/compare/7870b553...634b556a) restore cross-chat quote drafts and interrupted scheduled edits. The scheduled queue supports changing repeat intervals.
- [#194–#196](https://github.com/samoylenkodmitry/crangram/compare/634b556a...a124e07b) enforce updated moderation rights and preserve filters while paging through join requests. Cloud drafts retain the source of a quote.
- [#197–#200](https://github.com/samoylenkodmitry/crangram/compare/a124e07b...527867fe) cover Live Photo uploads and playback, gallery spoilers and floating round videos.
- [#201–#203](https://github.com/samoylenkodmitry/crangram/compare/527867fe...14087d28) add per-chat retention and real MP4 quality selection. A [timed link](https://telegram.org/blog/ai-sticker-search-video-improvements) can open a post at the copied playback position.
- [#204](https://github.com/samoylenkodmitry/crangram/pull/204) adds timed mutes to the [forum menu](crates/crangram-ui/tests/forum_topics.rs). The [client](crates/crangram-client/tests/transfers/topic_actions.rs) checks the server response before changing the topic. See G02 in #39.
- [#205](https://github.com/samoylenkodmitry/crangram/pull/205) adds a confirmation step. [Incoming Telegram links](crates/crangram-ui/tests/notification_taps.rs) show a destination and the active account before navigation. A change of account dismisses the prompt. See M16 and X04 in #39.
- [#206](https://github.com/samoylenkodmitry/crangram/pull/206) adds file recovery. [Resume upload](crates/crangram-client/tests/transfers/offline_composer/resume.rs) continues an interrupted cloud document after a restart. The [composer](crates/crangram-ui/tests/composer.rs) distinguishes a paused upload from a missing delivery receipt. See A12 in #39.
- Invoice previews use [Telegram’s currency metadata](https://core.telegram.org/bots/payments/currencies.json). The [Receipt button](https://core.telegram.org/method/payments.getPaymentReceipt) opens read-only payment details. View message returns to the original receipt. Channel inboxes show the current Stars price for a direct message. Unpaid invoices support order review and delivery quotes. One-time Stars invoices from identified bots have a separate confirmation step. Private chats support Stars fees for texts, attachments and forwards. Eligible one-time orders offer saved methods and [provider-hosted entry](https://core.telegram.org/api/payments). The buyer confirms the payment separately. See E02 and E03 in #39.
- [#207](https://github.com/samoylenkodmitry/crangram/pull/207) fixes long jumps and returns to replies. The [history tests](crates/crangram-ui/tests/large_history.rs) check the destination and draft across 10,000 messages.
- Settings shows the [Stars balance](https://core.telegram.org/method/payments.getStarsStatus) on request. The [client](crates/crangram-client/tests/transfers/stars_balance.rs) keeps fractional amounts and accepts a newer Telegram update during a refresh. The [transaction list](https://core.telegram.org/method/payments.getStarsTransactions) shows pending transfers and refunds. Switching accounts clears both views. See E03 in #39.
- [Order review](https://github.com/samoylenkodmitry/crangram/pull/212) shows the delivery quote before payment. [Private chats](https://github.com/samoylenkodmitry/crangram/pull/213) check the price for the current account. The composer keeps the draft if the check fails. Private texts and [channel inbox messages](https://github.com/samoylenkodmitry/crangram/pull/246) require explicit confirmation before spending Stars.
- [Protected albums](https://github.com/samoylenkodmitry/crangram/pull/214) show public thumbnails. A reconnect can recover an [unlock missed while offline](crates/crangram-client/tests/transfers/paid_media.rs) for a visible photo. A complete [album](crates/crangram-ui/tests/ux_gallery_profiles.rs) opens in the gallery. Checkout and playback on physical devices still need verification under E03.

**How to read the tables**

| Status | Behaviors | Evidence |
| --- | ---: | --- |
| Tested | 623 | A public offline test covers the action. The label describes coverage in source. It does not confirm a run on the latest commit. UI tests can stop at command dispatch. Client tests can use simulated Telegram responses. |
| Partial | 45 | CranGram implements part of the workflow. The row names the remaining check. |
| Device | 46 | Verification requires a platform service, a device or live delivery. |
| Eligibility | 36 | Telegram restricts access by account, region, payment or server policy. These rows make no support claim. |
| In v0.1.20 | 47 | The [tagged source](https://github.com/samoylenkodmitry/crangram/tree/v0.1.20) includes the change. The row links its evidence. |
| In v0.1.21 | 6 | The [release](https://github.com/samoylenkodmitry/crangram/releases/tag/v0.1.21) includes desktop and iOS builds. The Android build failed. |
| In v0.1.22 | 5 | The [tagged source](https://github.com/samoylenkodmitry/crangram/tree/v0.1.22) includes the change. [Issue #52](https://github.com/samoylenkodmitry/crangram/issues/52) tracks package verification. |

The [offline suite at #208](https://github.com/samoylenkodmitry/crangram/pull/208) covered 1,219 client and UI tests in 134 targets. The [source inventory](scripts/telegram_methods.py) found direct references to 451 of 913 declarations in [Telegram layer 237](schemas/api.tl). This count includes low-level operations. Some declarations serve bots or restricted services. A reference alone gives no evidence of a working user interface.

**Browse by area**

- [Screen reports and small details](#screen-reports-and-small-details) · [Registration and sign-in](#registration-and-sign-in) · [Accounts and access](#accounts-and-access)
- [Privacy and Secret Chats](#privacy-and-secret-chats) · [Chat list and navigation](#chat-list-and-navigation) · [Folders and shared lists](#folders-and-shared-lists)
- [Search and discovery](#search-and-discovery) · [Saved Messages and history](#saved-messages-and-history) · [Message editing and formatting](#message-editing-and-formatting)
- [Selection and replies](#selection-and-replies) · [Forwarding and link previews](#forwarding-and-link-previews) · [Drafts and delivery recovery](#drafts-and-delivery-recovery)
- [Scheduled messages and reminders](#scheduled-messages-and-reminders) · [Polls and quizzes](#polls-and-quizzes) · [Checklists and shared tasks](#checklists-and-shared-tasks)
- [Reactions and effects](#reactions-and-effects) · [Stickers and GIFs](#stickers-and-gifs) · [Photos and the media editor](#photos-and-the-media-editor)
- [Full-screen viewer and disappearing media](#full-screen-viewer-and-disappearing-media) · [Audio player and voice notes](#audio-player-and-voice-notes) · [Video and round notes](#video-and-round-notes)
- [Downloads and local storage](#downloads-and-local-storage) · [Contacts and profiles](#contacts-and-profiles) · [Shared media and files](#shared-media-and-files)
- [Contacts and location sharing](#contacts-and-location-sharing) · [Forums and topic navigation](#forums-and-topic-navigation) · [Groups and moderation](#groups-and-moderation)
- [Channels and comments](#channels-and-comments) · [Communities and group messages](#communities-and-group-messages) · [Calls and live broadcasts](#calls-and-live-broadcasts)
- [Bots and Mini Apps](#bots-and-mini-apps) · [Stories and highlights](#stories-and-highlights) · [Notifications and background delivery](#notifications-and-background-delivery)
- [Reading and languages](#reading-and-languages) · [Links and external sharing](#links-and-external-sharing) · [Appearance and accessibility](#appearance-and-accessibility)
- [Connectivity and platform integration](#connectivity-and-platform-integration) · [Premium and payment flows](#premium-and-payment-flows) · [Gifts and channel revenue](#gifts-and-channel-revenue)
- [Business and automation](#business-and-automation) · [Identity and regional services](#identity-and-regional-services)

### Screen reports and small details

[Effects picker](https://telegram.org/blog/message-effects-and-more) · [GIFs](https://core.telegram.org/api/gifs) · [Frequent peers](https://core.telegram.org/api/top-rating) · [Playlists](https://telegram.org/blog/pinned-messages-locations-playlists) · [iOS client](https://github.com/TelegramMessenger/Telegram-iOS)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Recognize an effect before sending | In v0.1.20 | The grid shows emoji and access labels. Supported animated stickers use a visible tile preview. A broken sticker or reduced motion leaves the emoji available. | [#133](https://github.com/samoylenkodmitry/crangram/pull/133) · [UI](crates/crangram-ui/tests/effects_dice_emoji.rs) · [#137](https://github.com/samoylenkodmitry/crangram/pull/137) |
| Browse the complete effects catalog | In v0.1.20 | The grid scrolls past ten entries. The narrow layout test selects item 18 and checks Premium restrictions. | [#133](https://github.com/samoylenkodmitry/crangram/pull/133) · [UI](crates/crangram-ui/tests/effects_dice_emoji.rs) |
| See a moving GIF inside a bubble | Partial | Data & Auto-Download has independent [autoplay switches](https://translations.telegram.org/screenshots/6559/phrase/Telegram.DataAndStorageViewController) for GIFs and videos. The [client](crates/crangram-client/src/client/data_usage/autoplay.rs) stores each account’s choices on this device. GIF autoplay defaults to on. [Muted video previews](crates/crangram-ui/src/media_player.rs) default to off and require a complete local file in the part cache. Power saving and Reduce Motion can pause previews. A cached image GIF without a thumbnail shows a still when autoplay is off. A missing cloud GIF file offers a new download. These changes have source checks only. GIFs respect the selected video limit. A metered link also uses the mobile limit when Wi-Fi is selected. Tap the [download button](crates/crangram-client/tests/transfers/downloads.rs) to fetch a skipped GIF. The muted MP4 player keeps the thumbnail until the first frame. A tap can expand a playing GIF before the transfer finishes. The [viewer](crates/crangram-ui/src/media_player.rs) reuses the active stream and leaves the music player in control of system audio. [Cranpose #4140](https://github.com/samoylenkodmitry/Cranpose/pull/4140) supplies [GIF image playback](crates/crangram-ui/src/media_player/image_gif.rs) with frame timing and transparency. The image decoder waits for a complete file. The bubble and viewer use the same [file signature](crates/crangram-client/src/storage.rs) when the sender mislabels a GIF or MP4. The viewer reuses the loaded bytes. Opening from an album or with autoplay off checks the cache first. The new regression has not run. The full-screen viewer supports pinch zoom and pan. This path still needs device verification. A [native macOS test](https://github.com/samoylenkodmitry/crangram/issues/52#issuecomment-8221087209) showed motion from a cached clip. A [physical Android test](https://github.com/samoylenkodmitry/crangram/issues/52#issuecomment-8225753951) showed motion from a cold cache and a full loop. The [partial download](https://github.com/samoylenkodmitry/crangram/issues/52#issuecomment-8226120188) also played before the last part arrived. An [iOS 27.2 simulator run](https://github.com/samoylenkodmitry/crangram/issues/52#issuecomment-8248878817) matched all 48 frames of a cached test clip across three loops. The [iPhone 15 runner](https://github.com/samoylenkodmitry/crangram/issues/52#issuecomment-8270272985) timed out before frame capture. Physical iPhone playback remains unverified. | [#133](https://github.com/samoylenkodmitry/crangram/pull/133) · [UI](crates/crangram-ui/tests/media_playback.rs) |
| Recover from a failed GIF frame | In v0.1.20 | Retry reopens an interrupted stream inside the muted bubble. The client reuses cached parts. A local clip retries its decoder. Phone network changes still need a check. | [UI](crates/crangram-ui/tests/media_playback.rs) · [Client](crates/crangram-client/tests/transfers/streams.rs) |
| Read the first chat below Frequent | In v0.1.20 | Empty Search shows frequent contacts above recent searches. The home list reserves no row for suggestions. A query hides the strip. | [#134](https://github.com/samoylenkodmitry/crangram/pull/134) · [UI](crates/crangram-ui/tests/top_peers.rs) |
| Reach the last folder on a narrow screen | In v0.1.20 | The selected tab stays in view after a badge change or rotation at 130% text size. | [#139](https://github.com/samoylenkodmitry/crangram/pull/139) · [UI](crates/crangram-ui/tests/chat_list.rs) |
| Identify a long title during playback | In v0.1.20 | The bar wraps the duration on narrow screens. Music uses the supplied title or a readable filename. The transfer keeps the original filename. | [Bar](https://github.com/samoylenkodmitry/Cranpose/pull/4028) · [Client](crates/crangram-client/tests/transfers/extended_profile.rs) · [UI](crates/crangram-ui/tests/audio_queue.rs) |
| Read a post with the player open | In v0.1.20 | The player used 76.5 points of height in a 320-point Metal preview with the duration on a separate line. The queue opens in a sheet. The [playback test](crates/crangram-ui/tests/media_playback.rs) checks that the bar keeps the same track when buffering ends. | [#135](https://github.com/samoylenkodmitry/crangram/pull/135) · [UI](crates/crangram-ui/tests/audio_queue.rs) |
| Tap comments above the channel mute bar | In v0.1.20 | Posts and albums use a glass comments button. A long signature moves the timestamp group below the button on narrow screens. A tap opens the thread above Unmute during playback. | [UI](crates/crangram-ui/tests/discussion.rs) · [Albums](crates/crangram-ui/tests/albums_and_info.rs) |
| Scrub from the system player | Device | The offline player keeps seek commands on the active track during muted GIF playback. [Full-screen GIFs](crates/crangram-ui/tests/media_playback.rs) now retain the current track. The expanded viewer needs a hardware check. Check system controls with the phone locked. | [#133](https://github.com/samoylenkodmitry/crangram/pull/133) · [UI](crates/crangram-ui/tests/audio_queue.rs) |
| Handle repeated Play or Pause events | In v0.1.20 | Cranpose applies each command once. A second Pause leaves the track paused. A second Play leaves it playing. | [#133](https://github.com/samoylenkodmitry/crangram/pull/133) · [UI](crates/crangram-ui/tests/audio_queue.rs) |

### Registration and sign-in

<details>
<summary>18 checks · A01–A04</summary>

[Authorization](https://core.telegram.org/api/auth) · [Terms](https://core.telegram.org/api/terms) · [QR sign-in](https://core.telegram.org/api/qr-login) · [Two-step verification](https://core.telegram.org/api/srp) · [Passkeys](https://core.telegram.org/api/passkeys)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Cancel an outstanding sign-in | Tested | A pending phone request can be cancelled during reconnect. | [UI](crates/crangram-ui/tests/sign_in.rs) |
| Enter a numeric login code | Tested | The form accepts formatted paste and checks the digit count from Telegram. The warning clears when the input is valid. | [UI](crates/crangram-ui/tests/verification.rs) |
| Enter an SMS word or phrase | Tested | The form preserves internal spaces and letters. | [UI](crates/crangram-ui/tests/verification.rs) |
| Request a replacement code | Tested | The server deadline gates resend. | [UI](crates/crangram-ui/tests/verification.rs) |
| Set or correct a login email | Tested | The email challenge supports changing the address. | [UI](crates/crangram-ui/tests/verification.rs) |
| Use an existing login email | Tested | The code form uses the masked destination. A [reset offer](https://core.telegram.org/constructor/auth.sentCodeTypeEmailCode) shows the server deadline in local time. The user must confirm a [reset](https://core.telegram.org/method/auth.resetLoginEmail) or continuation for the current challenge. A [new challenge](crates/crangram-client/tests/transfers/verification.rs) invalidates the old confirmation. Live recovery needs an eligible account. | [UI](crates/crangram-ui/tests/verification.rs) |
| Complete external verification challenges | Tested | Fragment handoff reports open errors and active status, cancellation sends `auth.cancelCode`, and external challenges offer direct resend and QR fallback. | [Client](crates/crangram-client/tests/transfers/parity_wave3b.rs) · [UI](crates/crangram-ui/tests/parity_wave3b.rs) |
| Register a new number | Tested | The client validates names and sends one verified challenge. | [Client](crates/crangram-client/tests/transfers/registration.rs) |
| Review the terms before registration | Tested | Closing the terms leaves consent unset. Back returns to phone entry. | [UI](crates/crangram-ui/tests/sign_in.rs) |
| Choose whether contacts receive a join notice | Tested | Registration accepts the opt-out even without a terms prompt. | [UI](crates/crangram-ui/tests/sign_in.rs) |
| Handle expired registration | Tested | A stale verification cannot create an account. | [Client](crates/crangram-client/tests/transfers/registration.rs) |
| Refresh an expired login QR code | Tested | Only the visible code refreshes. Reconnection consumes one expiry. | [UI](crates/crangram-ui/tests/qr_expiry.rs) |
| Scan a QR code to approve a login | Tested | Settings → Active Sessions opens the cross-platform camera QR scanner (`rememberCameraQrCodes`) or manual `tg://login?token=` fallback and confirms via `auth.acceptLoginToken`. | [UI](crates/crangram-ui/tests/qr_login_scanner.rs) · [Client](crates/crangram-client/tests/transfers/devices.rs) |
| Recover a forgotten two-step password | Tested | The password screen offers email recovery and cancellation. | [UI](crates/crangram-ui/tests/two_step.rs) |
| Change or disable two-step verification | Tested | The panel handles pending email verification and confirms removal. | [UI](crates/crangram-ui/tests/two_step.rs) · [Client](crates/crangram-client/tests/transfers/two_step.rs) |
| Start or cancel passkey login | Tested | The sign-in screen dispatches the challenge and cancellation. | [UI](crates/crangram-ui/tests/passkeys.rs) |
| Add or delete a passkey | Tested | The settings panel lists credentials and confirms deletion. | [UI](crates/crangram-ui/tests/passkeys.rs) · [Client](crates/crangram-client/tests/transfers/passkeys.rs) |
| Complete a platform passkey prompt | Tested | Sign-in and Settings passkey panels invoke Cranpose's `passkeys` WebAuthn service (`Use::passkeys()`, Apple `AuthenticationServices`, Android Credential Manager, Web `navigator.credentials`) and submit the signed response directly, keeping manual fallback fields when unsupported. | [UI](crates/crangram-ui/tests/cranpose_services.rs) · [Client](crates/crangram-client/tests/transfers/passkeys.rs) |

</details>

### Accounts and access

<details>
<summary>17 checks · A05–A11</summary>

[Auth](https://core.telegram.org/api/auth) · [Account deletion](https://core.telegram.org/api/account-deletion) · [Privacy](https://core.telegram.org/api/privacy) · [Block](https://core.telegram.org/api/block) · [FAQ](https://telegram.org/faq)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Add and switch accounts | Tested | Settings enforces the free account limit and supports cancelling an added account. Switching accounts closes the previous navigation stack and cancels voice search. The [repository](crates/crangram-ui/src/data/telegram_repository.rs) rejects delayed actions from the previous visit even after a switch back. | [UI](crates/crangram-ui/tests/multi_account.rs) · [Search](crates/crangram-ui/tests/cranpose_services.rs) |
| Sign out of one account | Tested | Other accounts remain available. | [UI](crates/crangram-ui/tests/multi_account.rs) · [Client](crates/crangram-client/tests/transfers/multi_account.rs) |
| Keep transfers separate across accounts | Tested | Restoration and logout act on the selected account. | [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| Change the account phone number | Tested | The change flow offers code confirmation, resend and cancellation. | [UI](crates/crangram-ui/tests/account_lifecycle.rs) |
| Review a new device login | Tested | The panel requests review before it offers session permissions. | [UI](crates/crangram-ui/tests/groups_links_sessions.rs) |
| End a remote session | Tested | The active devices panel dispatches termination for the chosen device. | [UI](crates/crangram-ui/tests/groups_links_sessions.rs) · [Client](crates/crangram-client/tests/transfers/devices.rs) |
| Disconnect one or all website logins | Tested | Separate confirmations block repeated actions until acknowledgement. | [UI](crates/crangram-ui/tests/groups_links_sessions.rs) · [Client](crates/crangram-client/tests/transfers/websites.rs) |
| Set an inactivity deadline | Tested | Confirmation shows the server value. Retry avoids saving a default. | [UI](crates/crangram-ui/tests/groups_links_sessions.rs) |
| Delete an account deliberately | Tested | The form requires an explicit confirmation phrase and stays separate from sign-out. | [UI](crates/crangram-ui/tests/account_lifecycle.rs) |
| Block or unblock someone | Tested | The blocked list pages results and prevents duplicate actions. | [UI](crates/crangram-ui/tests/groups_links_sessions.rs) · [Client](crates/crangram-client/tests/transfers/blocked.rs) |
| Report a message | Tested | The form follows server reasons and requests required comments. | [UI](crates/crangram-ui/tests/reporting.rs) |
| Report spam or an entire peer | Tested | The profile offers a separate report path. | [UI](crates/crangram-ui/tests/reporting.rs) · [Client](crates/crangram-client/tests/transfers/reporting.rs) |
| Require local unlock on resume | Tested | The app checks ownership after loss of focus and restart. | [UI](crates/crangram-ui/tests/device_lock.rs) |
| Unlock with a device credential and set an idle timeout | Device | Enabling the lock withdraws tracked notification previews. A foreground lock interrupts recording and closes view-once media. Voice search discards interim speech on pause or lock. App lock offers Off, 1 or 5 minutes, 1 or 5 hours. [Cranpose #4155](https://github.com/samoylenkodmitry/Cranpose/pull/4155) reports input across windows. Pause still locks immediately. Check device authentication, cancellation and expiry on hardware. | [UI](crates/crangram-ui/tests/device_lock.rs) |
| Set an application-only passcode | Tested | A local PIN works without device biometrics. The app restores the lock after restart. | [UI](crates/crangram-ui/tests/passcode_privacy_cache.rs) |
| Request capture protection as soon as an enabled app lock engages | Tested | A pause or manual lock acquires Cranpose screen protection before the next frame. An unsuccessful unlock leaves it active. Another protected surface can keep its own lease after unlock. | [Client](crates/crangram-client/tests/transfers/notifications.rs) · [UI](crates/crangram-ui/tests/device_lock.rs) |
| Protect the app switcher and clipboard | Device | Check background snapshots and copied text after lock. | [UI](crates/crangram-ui/tests/device_lock.rs) |

</details>

### Privacy and Secret Chats

<details>
<summary>22 checks · A06 A11 A13 A14</summary>

[Privacy](https://core.telegram.org/api/privacy) · [Content protection](https://core.telegram.org/api/content-protection) · [Secret Chats](https://core.telegram.org/api/end-to-end) · [End to end/pfs](https://core.telegram.org/api/end-to-end/pfs)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Load audience rules | Tested | Settings requests all 14 [privacy categories](https://core.telegram.org/api/privacy) in the current schema. Each editor waits for Telegram’s reply. | [Client](crates/crangram-client/tests/transfers/privacy.rs) |
| Choose who can use direct connections for calls | Tested | The [peer-to-peer rule](https://core.telegram.org/constructor/inputPrivacyKeyPhoneP2P) saves separately from the call audience. An actual call still needs a routing check. | [Client](crates/crangram-client/tests/transfers/privacy.rs) |
| Set a bio audience | Tested | The [bio](https://core.telegram.org/constructor/inputPrivacyKeyAbout) accepts its own audience and exceptions. | [UI](crates/crangram-ui/tests/privacy.rs) |
| Set a birthday audience | Tested | The [birthday rule](https://core.telegram.org/constructor/inputPrivacyKeyBirthday) changes visibility and preserves the date. | [Client](crates/crangram-client/tests/transfers/privacy.rs) |
| Set a profile music audience | Tested | The [music rule](https://core.telegram.org/constructor/inputPrivacyKeySavedMusic) controls visibility of songs on the profile. | [UI](crates/crangram-ui/tests/privacy.rs) |
| Choose whose gifts appear automatically | Tested | The [gift rule](https://core.telegram.org/constructor/inputPrivacyKeyStarGiftsAutoSave) supports individual and group exceptions. | [Client](crates/crangram-client/tests/transfers/privacy.rs) |
| Exempt senders from paid messages | Eligibility | The [exceptions editor](crates/crangram-ui/src/privacy_dialog.rs) lets you exempt additional users or groups without editing your contacts. An eligible account must verify [Telegram’s fee rules](https://core.telegram.org/api/paid-messages) for first contact through a group. | [Client](crates/crangram-client/tests/transfers/privacy.rs) |
| Save individual privacy exceptions | Tested | The editor waits for server data and preserves exceptions outside the first page. | [UI](crates/crangram-ui/tests/privacy.rs) |
| Reach all privacy choices on short screens | In v0.1.20 | Short settings screens scroll to the last choice. Back returns to the previous screen. | [PR #129](https://github.com/samoylenkodmitry/crangram/pull/129) |
| Set separate phone discoverability | In v0.1.22 | A hidden phone number reveals a separate [lookup rule](https://core.telegram.org/constructor/inputPrivacyKeyAddedByPhone). Everybody and My Contacts change lookup independently of visibility. | [UI](crates/crangram-ui/tests/privacy.rs) · [Client](crates/crangram-client/tests/transfers/privacy.rs) |
| Hide read time and last seen independently | In v0.1.20 | The private read time switch changes the read timestamp setting. The request preserves the other privacy fields. | [UI](crates/crangram-ui/tests/passcode_privacy_cache.rs) · [Client](crates/crangram-client/tests/transfers/archive_snooze.rs) |
| Restrict forwarding in a private chat | Tested | Requests, consents to, and reverses 1:1 private chat sharing restrictions via `messages.toggleNoForwards` with actionable consent cards and Chat Info protection toggles. | [Client](crates/crangram-client/tests/transfers/parity_wave3a.rs), [UI](crates/crangram-ui/tests/parity_wave3a.rs) |
| Prevent copying protected excerpts | Tested | The message and selection menus both reject copying and quoting. | [UI](crates/crangram-ui/tests/composer.rs) |
| Prevent restricted forwards | Tested | The chooser excludes protected, pending and secret messages. | [UI](crates/crangram-ui/tests/forwarding.rs) |
| Recheck photo access before export | Tested | Gallery navigation revokes stale save and share actions. A timer also disables export. The client checks the original still before handoff. Inline previews stay visible without Save or Share. A download action requests the full rendition after a failure or a size limit. | [UI](crates/crangram-ui/tests/ux_gallery_profiles.rs) |
| Restrict downloads during audio playback | Tested | The queue removes Download when the chat protects the track. Playback remains available. | [Queue](crates/crangram-ui/tests/audio_queue.rs) |
| Restrict saving from a video player | Tested | The player observes content protection while the video is open. | [Player](crates/crangram-ui/tests/media_playback.rs) |
| Recheck a pending attachment save | Tested | A caption edit preserves the request. A file replacement or content protection revokes it. A lock cancels Save even after a quick unlock. The user can request a new save after unlocking. | [Files](crates/crangram-client/tests/transfers/downloads.rs) · [Photos](crates/crangram-client/tests/transfers/photos.rs) |
| Enforce protection in native share sheets | Device | The gallery checks the original at handoff. JSON and HTML exports omit protected or expiring messages. The [archive index](crates/crangram-client/src/client/data_portability/archive.rs) rechecks the included IDs before writing. Browse Last Export appears after a successful JSON save with current access. Verify permission changes during the native picker and after backgrounding. | [UI](crates/crangram-ui/tests/ux_gallery_profiles.rs) · [Save](crates/crangram-ui/src/save_files.rs) |
| Start a device-specific secret conversation | Partial | The core supports secret chats. Verify the invitation lifecycle on paired devices. | [Client](crates/crangram-client/tests/transfers/secret_expiry.rs) |
| Compare the secret chat verification image | Device | The UI displays an identicon and fingerprint. Check that paired devices agree after re-entry. | [Code](https://github.com/samoylenkodmitry/crangram/blob/v0.1.20/crates/crangram-ui/src/secret_sheet.rs#L73) |
| Exclude secret chats from scheduling | Tested | The composer hides cloud scheduling. | [UI](crates/crangram-ui/tests/scheduled_outbox.rs) |
| Rotate or discard a secret chat key | Partial | The client has rekey and discard handlers. Verify recovery across interrupted rotations. | [Code](https://github.com/samoylenkodmitry/crangram/blob/v0.1.20/crates/crangram-client/src/client/secret.rs#L173) |
| Handle a gap in secret chat updates | Tested | The offline test covers out-of-order arrival and device discard. | [Client](crates/crangram-client/tests/transfers/secret_expiry.rs) |
| Show secret chat typing and read indicators | Partial | The earlier audit found support for updates. Verify per-message read states on both devices. | [Audit](https://github.com/samoylenkodmitry/crangram/pull/131) |
| Open a secret attachment | Device | Verify encrypted photos and files on the receiving device and expiry of temporary copies. | [Client](crates/crangram-client/tests/transfers/secret_expiry.rs) |
| Recover disappearing messages after restart | Tested | Client tests cover expiry across a restart and offline periods. | [Client](crates/crangram-client/tests/transfers/secret_expiry.rs) |
| Check screenshot alerts in a secret chat | Tested | Secret chats hold Cranpose screen-capture protection (`ProtectScreenCapture`), report OS screenshot events via encrypted `DecryptedMessageAction::ScreenshotMessages`, and decode incoming screenshot alerts into service notices. | [Client](crates/crangram-client/tests/transfers/secret_expiry.rs) · [UI](crates/crangram-ui/tests/cranpose_native_parity.rs) |

</details>

### Chat list and navigation

<details>
<summary>20 checks · D01–D04 D10 X03</summary>

[Folders](https://core.telegram.org/api/folders) · [Frequent peers](https://core.telegram.org/api/top-rating) · [Chat folders](https://telegram.org/blog/folders) · [Clients and source](https://telegram.org/apps)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Reach folders from the header | Tested | Folder tabs fit between the menu and search controls at 320 logical pixels with 130% text. The first chat uses the full width. | [Layout](crates/crangram-ui/tests/chat_list.rs) |
| See scroll position during motion | Tested | The chat list shows the scroll bar during a drag and hides it at rest. | [List](crates/crangram-ui/tests/chat_list.rs) |
| Switch folders with a swipe | Tested | A horizontal swipe moves between adjacent folders. | [UI](crates/crangram-ui/tests/chat_list.rs) |
| Jump to a distant folder | In v0.1.20 | A tap selects a distant folder. The selected tab stays visible after a rename or a badge resize. Tests cover rotation at 130% text size and manual scrolling. | [UI](crates/crangram-ui/tests/chat_list.rs) |
| Return to each folder position | Tested | Opening a chat preserves the folder scroll position. | [UI](crates/crangram-ui/tests/chat_list.rs) |
| Open chat actions without entering | Tested | A long press opens actions on the chosen row. | [UI](crates/crangram-ui/tests/chat_list.rs) |
| Keep a moving conversation identifiable | Tested | A new message moves the conversation toward the top. | [UI](crates/crangram-ui/tests/motion.rs) |
| Read mentions separately from reactions | Tested | Rows show each nonzero count independently. | [UI](crates/crangram-ui/tests/unread_alerts.rs) |
| See a media thumbnail beside a chat preview | In v0.1.20 | A chat row shows its media thumbnail next to the preview when the image is available. | [#156](https://github.com/samoylenkodmitry/crangram/pull/156) · [UI](crates/crangram-ui/tests/chat_swipe_and_thumbs.rs) |
| Pull down to reveal archived chats | Tested | The archive banner can be hidden above All Chats and revealed by pulling down at the top via Cranpose `NestedScroll` (pulling further opens Archive directly). | [UI](crates/crangram-ui/tests/archive_pull_and_peek.rs) |
| Preview a chat without marking it read | Tested | Long-pressing a chat avatar or picking Preview chat from chat actions loads a scrollable read-only message preview without dispatching `ReadHistory` or clearing unread counts. | [UI](crates/crangram-ui/tests/archive_pull_and_peek.rs) · [Client](crates/crangram-client/tests/transfers/dialog_mark.rs) |
| Configure swipe actions on chat rows | In v0.1.20 | Appearance settings choose the action for each direction. A swipe toward an adjacent folder changes folders. | [#156](https://github.com/samoylenkodmitry/crangram/pull/156) · [UI](crates/crangram-ui/tests/chat_swipe_and_thumbs.rs) |
| Open or remove a frequent peer | In v0.1.20 | Empty Search requests missing photos for visible suggestions. Frequent and Recent show a late photo before the chat list reaches that peer. A tap records only the selected peer. | [UI](crates/crangram-ui/tests/top_peers.rs) · [Client](crates/crangram-client/tests/transfers/top_peers.rs) |
| Disable or clear frequent contacts | Tested | Settings supports opt-out and confirmed clearing. | [UI](crates/crangram-ui/tests/top_peers.rs) · [Client](crates/crangram-client/tests/transfers/top_peers.rs) |
| Reorder pinned conversations | Tested | The chat menu moves pinned dialogs. Custom folders now use their own pins for menu actions, swipes and row order. Unpinning keeps the chat in the folder. These changes have source checks only. | [UI](crates/crangram-ui/tests/dialog_batch.rs) |
| Apply a batch action to chats | Tested | The panel displays individual failure reasons. | [UI](crates/crangram-ui/tests/dialog_batch.rs) · [Client](crates/crangram-client/tests/transfers/dialog_batch.rs) |
| Change selection during history deletion | Tested | Changing the selection invalidates confirmation even at the same count. | [UI](crates/crangram-ui/tests/dialog_batch.rs) |
| Open the archive | Tested | The grouped banner opens the archived folder. | [UI](crates/crangram-ui/tests/ux_gallery_profiles.rs) |
| Set archive behavior | Tested | The options wait for loaded preferences before editing. | [UI](crates/crangram-ui/tests/archive_snooze.rs) |
| Snooze an archived conversation | Tested | The quick menu supports timed snooze and archived mention indicators. [Custom durations](crates/crangram-ui/src/dialog_snooze/custom.rs) need a device check. | [UI](crates/crangram-ui/tests/archive_snooze.rs) |

</details>

### Folders and shared lists

<details>
<summary>8 checks · D01 D02</summary>

[Folders](https://core.telegram.org/api/folders) · [Folder navigation](https://telegram.org/blog/folders)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Create and remove a folder | Tested | Settings creates, reorders and deletes filters. A failed save keeps the draft open. A conflict lets the user reload the server version or save a regular folder as a new one. The new paths have source checks only. | [UI](crates/crangram-ui/tests/folders.rs) · [Client](crates/crangram-client/tests/transfers/folders.rs) |
| Edit included and excluded chats | Tested | The editor shows [Telegram’s configured limits](https://core.telegram.org/api/config#dialog_filters_chats_limit_default) for the signed-in plan. Pinned chats count once toward the included list. An over-limit folder can lose peers after a downgrade. Unknown limits defer to Telegram. These changes have source checks only. | [Client](crates/crangram-client/tests/transfers/folders.rs) |
| Read folder checkbox state | In v0.1.20 | The accessible checkbox change replaces a missing glyph. | [PR #129](https://github.com/samoylenkodmitry/crangram/pull/129) |
| Preview a shared folder | Tested | The preview lets a user join selected chats. | [UI](crates/crangram-ui/tests/shared_folders.rs) |
| Manage folder invitation links | Tested | The shared folder panel handles sharing and revocation. | [UI](crates/crangram-ui/tests/shared_folders.rs) · [Client](crates/crangram-client/tests/transfers/shared_folders.rs) |
| Review additions to a shared list | Tested | The banner offers updates and selective leave. | [UI](crates/crangram-ui/tests/shared_folders.rs) |
| Assign a folder icon and color | Tested | The editor adds, replaces or clears an emoji. Eligible accounts can enable [folder tags](https://core.telegram.org/api/folders#folder-tags) and choose a color or hide a label. The chat list shows confirmed folder memberships below the message preview. | [UI](crates/crangram-ui/tests/folders.rs) · [Client](crates/crangram-client/tests/transfers/folders.rs) |
| Choose the default folder at launch | Tested | CranGram keeps a launch choice per account on this device. Without an override it opens the first folder in [Telegram’s order](https://core.telegram.org/api/folders). Premium users can move All Chats in the editor. Unread updates keep its position. These changes have source checks only. | [Client](crates/crangram-client/tests/transfers/parity_wave3a.rs), [UI](crates/crangram-ui/tests/parity_wave3a.rs) |

</details>

### Search and discovery

<details>
<summary>22 checks · S01–S07 D11</summary>

[Search](https://core.telegram.org/api/search) · [Mentions](https://core.telegram.org/api/mentions) · [Frequent peers](https://core.telegram.org/api/top-rating) · [Public posts](https://telegram.org/blog/post-search-story-albums-and-more)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Recognize Saved Messages in recent searches | Tested | The account keeps its Saved Messages label after a status change. The list and recent searches use a dedicated icon. A separate [search change](crates/crangram-client/src/client/global_search.rs) matches the signed-in account before its history loads. The Samsung check found the missing result in 0.1.19. A device check of the fix remains open. | [Client](crates/crangram-client/tests/transfers/saved_chat.rs) · [Search](crates/crangram-ui/tests/top_peers.rs) |
| Search local and remote contacts | Tested | The directory ignores late results and avoids duplicates. | [UI](crates/crangram-ui/tests/directory_search.rs) |
| Search by handle | Tested | A local username match works before remote completion. | [UI](crates/crangram-ui/tests/directory_search.rs) |
| Find public chats outside the chat list | Tested | Global search combines local matches with [Telegram directory](https://core.telegram.org/method/contacts.search) results. A channel or bot can open even if the message search returns nothing. Only a selection enters recent searches. | [UI](crates/crangram-ui/tests/directory_search.rs) · [Client](crates/crangram-client/tests/transfers/global_search.rs) |
| Page global results | Tested | The client preserves message scope and rank across pages. | [Client](crates/crangram-client/tests/transfers/global_search.rs) |
| Narrow global results | Tested | The UI covers media, folder and chat-type filters. | [UI](crates/crangram-ui/tests/directory_search.rs) |
| Limit results to dates | Tested | The global calendar changes the request bounds. | [UI](crates/crangram-ui/tests/directory_search.rs) |
| Clear a recent search | Tested | The empty query view allows removing one peer. | [UI](crates/crangram-ui/tests/directory_search.rs) |
| Search one conversation without text | Tested | Media-only queries allow cancellation, clear and retry. | [UI](crates/crangram-ui/tests/search_filters.rs) |
| Combine sender, keyword and media | Tested | The filter distinguishes senders with the same display name. | [UI](crates/crangram-ui/tests/search_filters.rs) |
| Find senders outside loaded messages | Tested | The member query ignores stale directory results. | [UI](crates/crangram-ui/tests/search_filters.rs) · [Client](crates/crangram-client/tests/transfers/member_directory.rs) |
| Jump between matches | Tested | The in-chat controls move between results and close on Escape. | [UI](crates/crangram-ui/tests/pinned_and_search.rs) |
| Search a secret history locally | Tested | Local matches keep message recency despite nonsequential IDs. | [UI](crates/crangram-ui/tests/pinned_and_search.rs) |
| Open a full hashtag or cashtag | Tested | The tag action keeps the conversation open. | [UI](crates/crangram-ui/tests/groups_links_sessions.rs) · [Client](crates/crangram-client/tests/transfers/tags.rs) |
| Search public posts by keyword | Eligibility | Confirm the account quota and any charge prompt before expanding a search. | [Client](crates/crangram-client/tests/transfers/global_search.rs) |
| Jump to a day in chat history | Tested | The date divider opens a calendar with marked days and retry. | [UI](crates/crangram-ui/tests/chat_menu.rs) · [Client](crates/crangram-client/tests/transfers/calendar.rs) |
| Jump to an unread reaction or mention | Tested | Separate floating controls navigate and allow clearing all. | [UI](crates/crangram-ui/tests/unread_alerts.rs) |
| Open a result with Enter or the Search key | In v0.1.22 | Search defaults to the first matching chat or the first message when no chat matches. A change to the field invalidates the previous result. Invitations still require review. | [UI](crates/crangram-ui/tests/directory_search.rs) |
| Move through global search with the arrow keys | In v0.1.22 | Up and Down move between chats and messages. Enter opens the highlighted result. It stays visible after rotation at 130% text size. A refresh preserves the selection. Enter ignores removed results. | [UI](crates/crangram-ui/tests/directory_search.rs) |
| Resume typing after voice search | Tested | Escape, Cancel and Clear return focus to search. A finished transcript accepts edits immediately. A denied microphone prompt or a failed start or stop returns focus if the voice button still has it. These new regression cases await execution. A late result respects manual edits and any move to another control. | [UI](crates/crangram-ui/tests/cranpose_services.rs) |
| Dictate a search query | Tested | The microphone appears when Cranpose provides speech recognition. Command or Ctrl+K opens search. Tab reaches voice search. Enter starts or stops it. Escape cancels recognition. Closing search returns keyboard focus to the search button. Interim text stays local until a final transcript, manual edit or explicit submission. The field reports recognition failures through a Cranpose live region. Manual edits survive late transcripts. A permission grant starts dictation once. A repeated denial ends the pending request. A blocked microphone offers settings. Returning from settings requires another tap. [Cranpose #4177](https://github.com/samoylenkodmitry/Cranpose/pull/4177) retires cancelled speech requests. The search field ignores results from a previous request. A separate speech permission denial no longer points to the microphone. Offline cases cover the spoken actions. The Samsung on v0.1.44 showed the Android prompt. Back left search focused but incorrectly replaced retry with Settings. [Cranpose #4184](https://github.com/samoylenkodmitry/Cranpose/pull/4184) changes dismissal handling. Search announces cancellation and offers retry alongside Settings. Verify the new host, real speech and spoken feedback on devices. | [UI](crates/crangram-ui/tests/cranpose_services.rs) |
| Search for related channels from a result | Tested | Channel search results expose a direct Related action and Community Discovery switches between Global Recommendations and channel-scoped suggestions. | [UI](crates/crangram-ui/tests/community_discovery.rs), [UI](crates/crangram-ui/tests/parity_wave3a.rs) |

</details>

### Saved Messages and history

<details>
<summary>21 checks · S07 S08 M05 M15</summary>

[Saved messages](https://core.telegram.org/api/saved-messages) · [Read state](https://core.telegram.org/api/views) · [Pinned messages](https://core.telegram.org/api/pin) · [Updates](https://core.telegram.org/api/updates)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Browse saved copies by original chat | Tested | The source browser appears only in Saved Messages. | [UI](crates/crangram-ui/tests/saved_sources.rs) |
| Pin a saved source | Tested | The source view supports pin, retry and return to the list. | [UI](crates/crangram-ui/tests/saved_sources.rs) |
| Jump to a saved copy | Tested | A narrow screen opens the selected copy from its source. | [UI](crates/crangram-ui/tests/saved_sources.rs) |
| Filter saved items by tag | Tested | The filter keeps the source list and uses the selected reaction. | [UI](crates/crangram-ui/tests/saved_sources.rs) · [Client](crates/crangram-client/tests/transfers/saved_sources.rs) |
| Name a custom emoji tag | Tested | The editor keeps the selected emoji identity. | [UI](crates/crangram-ui/tests/saved_sources.rs) |
| Create saved tags on a real account | Eligibility | Check account eligibility and the error path if the server refuses the change. | [Client](crates/crangram-client/tests/transfers/saved_sources.rs) |
| Open at the first unread post | Tested | A partially read chat starts at its unread boundary. | [UI](crates/crangram-ui/tests/read_receipts.rs) |
| Mark only visible messages as read | Tested | A covered conversation keeps its unread state. | [UI](crates/crangram-ui/tests/albums_and_info.rs) · [UI](crates/crangram-ui/tests/read_receipts.rs) |
| Sync mention and reaction counts | Tested | Remote updates change local counts. A failed read restores the count. | [Client](crates/crangram-client/tests/transfers/unread_alerts.rs) |
| Review readers of a group message | Tested | The selected message opens a read-by panel. | [UI](crates/crangram-ui/tests/stickers_gifs_topics.rs) |
| Check the exact read time in a private chat | In v0.1.20 | The Read time action requests the timestamp for a read outgoing message. The client displays the time when Telegram supplies it. | [UI](crates/crangram-ui/tests/media_spoilers_read_emoji.rs) · [Client](crates/crangram-client/tests/transfers/rich_documents.rs) |
| Pin or unpin a message | Tested | The message menu pins a post. The banner can remove it. | [UI](crates/crangram-ui/tests/pinned_and_search.rs) |
| Browse and jump through multiple pins | Tested | The list pages pins and opens a selected item. | [UI](crates/crangram-ui/tests/pinned_and_search.rs) · [Client](crates/crangram-client/tests/transfers/pinned_list.rs) |
| Dismiss a pin locally | Tested | A reader can restore the banner without unpinning for others. | [UI](crates/crangram-ui/tests/pinned_and_search.rs) |
| Unpin all messages | Tested | The action requires confirmation and allows retry. | [UI](crates/crangram-ui/tests/pinned_and_search.rs) |
| Clear history by date range | Tested | The dialog hides ranges for ineligible chat types. A change to the account or history options cancels the review. | [UI](crates/crangram-ui/tests/history_cleanup.rs) |
| Respond to hidden channel history | Device | A [server cutoff](https://core.telegram.org/constructor/updateChannelAvailableMessages) removes posts through the last unavailable ID. Older responses skip those posts. Check the result from a second device. | [Cleanup](crates/crangram-client/src/client/revocation.rs) |
| Set a default auto-delete timer | Tested | Settings loads and updates the global timer. | [UI](crates/crangram-ui/tests/history_cleanup.rs) |
| Set a timer for one chat | Tested | The chat editor checks permissions before changing the timer. The client now compares the requested period with the server update for that chat. | [UI](crates/crangram-ui/tests/history_cleanup.rs) · [Client](crates/crangram-client/tests/transfers/history_cleanup.rs) |
| Choose who can still see selected messages | Device | The review offers only the audiences available for the full selection. Cancel keeps the selection. Verify permission changes on synthetic messages in a test group. | [Telegram](https://core.telegram.org/method/messages.deleteMessages) · [Review](crates/crangram-ui/src/message_removal.rs) · [Client](crates/crangram-client/src/client/messaging.rs) |
| Confirm history deletion for both sides | In v0.1.20 | The confirmation offers deletion on both sides. The current [client](crates/crangram-client/src/client/history_cleanup.rs) stops if revoke permission disappears. Clearing just your copy needs a separate confirmation. | [PR #129](https://github.com/samoylenkodmitry/crangram/pull/129) |

</details>

### Message editing and formatting

<details>
<summary>21 checks · M17–M19 M22 M23 B07</summary>

[Entities](https://core.telegram.org/api/entities) · [Mentions](https://core.telegram.org/api/mentions) · [Rich text](https://telegram.org/blog/communities-editor-invisible-messages) · [Inline documents](https://telegram.org/blog/welcome-messages-buttons-TG-13)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Send formatted text | Tested | The composer converts formatted selections to Telegram entities. The underline control and Ctrl or Command plus U use `<u>…</u>`. Applying a second style keeps the selection. | [UI](crates/crangram-ui/tests/composer_and_multiselect.rs) · [Client](crates/crangram-client/tests/markdown.rs) |
| Format a backwards selection | Tested | Only the selected range changes. | [UI](crates/crangram-ui/tests/composer_and_multiselect.rs) |
| Preserve code blocks | Tested | The parser retains language hints and unfinished markers. | [Client](crates/crangram-client/tests/markdown.rs) |
| Copy a code block with one tap | In v0.1.20 | Copy shows confirmation. Protected messages omit the control. A hidden spoiler keeps the code concealed. | [UI](crates/crangram-ui/tests/code_block_and_chat_info.rs) |
| Highlight code syntax by language | In v0.1.20 | The code viewer uses the language tag to choose token colors. Unknown tags use the generic rules. Selection keeps the original UTF-16 offsets. | [UI](crates/crangram-ui/tests/code_block_and_chat_info.rs) · [Colors](https://github.com/samoylenkodmitry/crangram/blob/v0.1.20/crates/crangram-ui/src/code_block.rs#L530) |
| Reveal a hidden text spoiler | Tested | Tap the animated cover to read the text. [Reply and notification previews](crates/crangram-client/src/rich_text.rs) conceal spoilers. [Quote previews](crates/crangram-client/tests/transfers/quotes.rs) preserve the original text and formatting for sending. | [UI](crates/crangram-ui/tests/media_spoilers_read_emoji.rs) |
| Expand a collapsed quotation | Tested | Edits preserve the quote flag and nested formatting. | [Client](crates/crangram-client/tests/transfers/quotes.rs) |
| Follow a labeled link | Tested | A tap opens the destination with the complete post address. | [UI](crates/crangram-ui/tests/groups_links_sessions.rs) |
| Copy several link destinations | Tested | Selected links follow timeline order. | [UI](crates/crangram-ui/tests/composer_and_multiselect.rs) |
| Complete a username at the caret | Tested | Suggestions preserve surrounding text and avoid invented handles. | [UI](crates/crangram-ui/tests/composer_and_multiselect.rs) |
| Mention a participant without a username | Tested | The resulting mention points to the peer and survives editing. | [UI](crates/crangram-ui/tests/peer_mentions.rs) |
| Browse long suggestion lists | Tested | A single touch row scrolls to later matches. | [UI](crates/crangram-ui/tests/composer_and_multiselect.rs) |
| Insert a formatted date | Tested | The date entity survives send and edit. | [UI](crates/crangram-ui/tests/rich_documents.rs) · [Client](crates/crangram-client/tests/transfers/rich_documents.rs) |
| Open an inline document | Tested | The reader requests missing content before showing the full document. | [UI](crates/crangram-ui/tests/rich_documents.rs) · [Client](crates/crangram-client/tests/transfers/rich_documents.rs) |
| Edit buttons inside a message | Tested | The rich document editor sends changes to buttons. | [UI](crates/crangram-ui/tests/rich_documents.rs) · [Client](crates/crangram-client/tests/transfers/rich_documents.rs) |
| Edit complex rich text visually | Tested | Rich Document composer offers visual Heading, Table, List, and Embedded Media controls, live block structure summary, and Undo after paste or formatting edits. | [UI](crates/crangram-ui/tests/rich_documents.rs), [UI](crates/crangram-ui/tests/parity_wave3a.rs) |
| Display an unsupported-message update prompt | Tested | Decodes `messageMediaUnsupported` into an update-required card with Cranpose app updater integration and a direct link to official CranGram releases. | [Client](crates/crangram-client/tests/transfers/parity_wave2.rs) · [UI](crates/crangram-ui/tests/parity_wave2.rs) |
| Edit without losing a draft | Tested | Cancelling, submitting or leaving an edit restores the previous composer text. | [UI](crates/crangram-ui/tests/composer.rs) |
| Replace an attachment on a sent message | In v0.1.20 | The [file picker](crates/crangram-ui/src/attachment_picker.rs) replaces media on a sent cloud message. It discards a pending result after lock or account switch. An unlocked trip to the system picker keeps the original destination. A replacement cancels a pending save. A caption edit keeps the interrupted download. | [#166](https://github.com/samoylenkodmitry/crangram/pull/166) · [UI](crates/crangram-ui/tests/replace_sent_media.rs) · [Client](crates/crangram-client/tests/transfers/replace_media.rs) · [Downloads](crates/crangram-client/tests/transfers/downloads.rs) |
| Send silently once | Tested | The composer clears silent mode after submission. | [UI](crates/crangram-ui/tests/composer_and_multiselect.rs) |
| Choose a posting identity | Tested | The picker hides a single choice and ignores an unavailable paid identity. | [UI](crates/crangram-ui/tests/send_as.rs) |

</details>

### Selection and replies

<details>
<summary>15 checks · M03 M18 M23</summary>

[Replies and quotes](https://telegram.org/blog/reply-revolution) · [Threads](https://core.telegram.org/api/threads) · [Content protection](https://core.telegram.org/api/content-protection)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Swipe a message to reply | Tested | A left swipe opens Reply and keeps the original bubble in place. | [UI](crates/crangram-ui/tests/cranpose_native_parity.rs) · [#140](https://github.com/samoylenkodmitry/crangram/pull/140) |
| Select a word inside a bubble | Tested | The selection menu offers a quote of the selected excerpt. | [UI](crates/crangram-ui/tests/composer.rs) |
| Move selection from post to comment | Tested | Only the newly selected comment supplies the quote. | [UI](crates/crangram-ui/tests/discussion.rs) |
| Draft a reply to a selected comment in another chat | Tested | Open composer preserves the discussion group, comment number and excerpt after the thread closes. Deleting the comment removes the quote. | [UI](crates/crangram-ui/tests/discussion.rs) · [Client](crates/crangram-client/tests/transfers/comments.rs) |
| Quote from an expanded block | Tested | The range keeps its offset in the original message. | [UI](crates/crangram-ui/tests/composer.rs) |
| Drag selection handles through a long post | Device | [Cranpose #4130](https://github.com/samoylenkodmitry/Cranpose/pull/4130) preserves the grab point while the finger moves a selection handle. Check auto-scroll and one visible toolbar near the keyboard on a phone. | [UI](crates/crangram-ui/tests/composer.rs) · [UI](crates/crangram-ui/tests/discussion.rs) |
| Dismiss a reply while writing | Tested | The draft stays in the field. | [UI](crates/crangram-ui/tests/composer.rs) |
| Open a quote from another chat | Tested | The client resolves the original peer and loads the message window. | [Client](crates/crangram-client/tests/transfers/quotes.rs) |
| Follow a quote into a forum | In v0.1.22 | The verified original opens in its named topic or General before the topic list loads. The client keeps nearby posts from other topics out of that view. | [Client](crates/crangram-client/tests/transfers/quotes.rs) · [Telegram reply headers](https://core.telegram.org/constructor/messageReplyHeader) |
| Disambiguate matching message numbers | Tested | A cross-chat quote opens the source instead of seeking local audio. | [UI](crates/crangram-ui/tests/media_playback.rs) |
| Reply with selected text in another chat | In v0.1.20 | The destination picker checks whether the new chat allows a reply. | [PR #128](https://github.com/samoylenkodmitry/crangram/pull/128) |
| Reply to a comment in another chat | In v0.1.20 | The destination picker carries the excerpt and preserves both drafts. | [PR #128](https://github.com/samoylenkodmitry/crangram/pull/128) |
| Change a reply target before sending | In v0.1.21 | Switching between a message and a selected excerpt keeps the draft. A tap on the reply banner opens the source without sending the draft. | [UI](crates/crangram-ui/tests/composer.rs) |
| Retry a missing or inaccessible cross-chat quote | In v0.1.22 | A missing post or revoked access keeps the reader on the reply. A late history page cannot reopen a [forbidden channel](https://core.telegram.org/constructor/channelForbidden). A new tap works after access returns. Screen readers announce the source author. | [Client](crates/crangram-client/tests/transfers/quotes.rs) · [UI](crates/crangram-ui/tests/media_playback.rs) |
| Navigate back after several reply jumps | In v0.1.21 | The arrow restores the previous row and scroll offset. A remote quote loads its own thread page. The return trip reloads the earlier page when needed. An unavailable target leaves the current page intact. | [UI](crates/crangram-ui/tests/discussion.rs) · [Topics](crates/crangram-ui/tests/forum_topics.rs) · [Chats](crates/crangram-client/tests/transfers/search_dates.rs) · [Comments](crates/crangram-client/tests/transfers/comments.rs) |

</details>

### Forwarding and link previews

<details>
<summary>12 checks · M07 M08 A13</summary>

[Forwarding and link layout](https://telegram.org/blog/reply-revolution) · [Preview lookup](https://core.telegram.org/method/messages.getWebPagePreview) · [Media sizing](https://core.telegram.org/constructor/webPage) · [Content protection](https://core.telegram.org/api/content-protection)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Select several messages | Tested | The action bar supports deletion and forwarding. | [UI](crates/crangram-ui/tests/composer_and_multiselect.rs) |
| Choose several recipients | Tested | Searching keeps the selection. Cancel sends nothing. | [UI](crates/crangram-ui/tests/forwarding.rs) |
| Attach a comment to a forward | Tested | Confirmation preserves the source draft. | [UI](crates/crangram-ui/tests/forwarding.rs) |
| Hide the author or caption | Tested | Eligible forwards offer switches. Polls hide them. | [UI](crates/crangram-ui/tests/forwarding.rs) |
| Forward a complete album | Tested | A selected item expands to the group on a narrow screen. | [UI](crates/crangram-ui/tests/forwarding.rs) · [Client](crates/crangram-client/tests/transfers/forwarding.rs) |
| Choose one link from several URLs | Tested | The picker recognizes labeled and plain links. | [UI](crates/crangram-ui/tests/link_previews.rs) |
| Move a preview above the text | Tested | Received cards follow the original placement. | [UI](crates/crangram-ui/tests/link_previews.rs) |
| Remove and restore a preview | Tested | The composer keeps the URL and isolates preview choices by draft. | [UI](crates/crangram-ui/tests/link_previews.rs) |
| Preserve a preview through edits | Tested | An unchanged link keeps its own layout and entity offsets. | [Client](crates/crangram-client/tests/transfers/link_previews.rs) |
| Inspect a live link card while typing | Tested | The cloud composer asks Telegram for the selected URL only. The sheet shows the page details and any inline thumbnail. Failed lookups offer Retry. Secret chats skip lookup. | [UI](crates/crangram-ui/tests/link_previews.rs) · [Client](crates/crangram-client/tests/transfers/link_previews.rs) |
| Choose a large or small link card | Tested | The sheet shows a thumbnail beside the text or a full-width photo below it. Size changes reuse the same lookup. Fixed previews keep their size. | [UI](crates/crangram-ui/tests/link_previews.rs) · [Client](crates/crangram-client/tests/transfers/link_previews.rs) |
| Move a forward to another recipient | Tested | "Change recipient" reopens the recipient chooser from a pending forward without sending to the first chat while keeping typed comments and hide-sender/caption options. | [UI](crates/crangram-ui/tests/parity_wave2.rs) |

</details>

### Drafts and delivery recovery

<details>
<summary>32 checks · M03 M04 A12 M09</summary>

[Drafts](https://core.telegram.org/api/drafts) · [Updates](https://core.telegram.org/api/updates) · [Errors](https://core.telegram.org/api/errors)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Save typing and clear a deleted draft | Tested | A burst results in one save. Empty text clears the draft. | [UI](crates/crangram-ui/tests/composer.rs) |
| Save just before backgrounding | Tested | The lifecycle callback flushes pending text once. | [UI](crates/crangram-ui/tests/draft_lifecycle.rs) |
| Accept a cloud draft on an untouched field | Tested | Remote changes avoid a second save and a typing event. | [UI](crates/crangram-ui/tests/composer.rs) |
| Keep local edits during a late update | Tested | A pending local deletion survives an arriving draft. | [UI](crates/crangram-ui/tests/composer.rs) |
| Keep drafts separate by forum topic | Tested | Switching topics flushes the old field and leaves sibling drafts intact. | [UI](crates/crangram-ui/tests/composer.rs) · [Client](crates/crangram-client/tests/drafts.rs) |
| Keep secret drafts off cloud storage | Tested | Secret chat targets produce no cloud draft request. | [Client](crates/crangram-client/tests/drafts.rs) |
| Restore formatted drafts and previews | Partial | A newer dated page or live update can replace or clear a confirmed chat or topic draft. Pending local edits survive restart. [Review](crates/crangram-ui/src/message_view/draft_review.rs) shows both drafts when a received copy differs from a pending edit. Choose the local draft to sync it or use the Telegram copy. A matching update clears the pending state. The [account cache](crates/crangram-client/src/storage/draft_cache/review.rs) keeps both copies through a restart, including a remote deletion. Review shows the last Telegram edit time when available. Chat and topic lists hide spoilers. Review supports separate spoiler switches for each copy. The [draft formatter](crates/crangram-client/src/rich_text.rs) preserves nested inline styles and formatted link labels. The [client](crates/crangram-client/src/client/draft_target.rs) waits for a choice before it retries. Check both choices on two devices. | [Client](crates/crangram-client/tests/transfers/drafts.rs) · [Code](https://github.com/samoylenkodmitry/crangram/blob/v0.1.20/crates/crangram-client/src/client/draft_target.rs#L190) |
| Hide or reposition a link preview without typing again | In v0.1.20 | The composer sends changes to the draft for the current chat or topic. Message edits leave the draft alone. | [UI](crates/crangram-ui/tests/link_previews.rs) · [Topic](crates/crangram-ui/tests/composer.rs) |
| Receive a preview change for unchanged text | In v0.1.20 | The open composer reflects a remote change without a second save or a typing notification. | [Client](crates/crangram-client/tests/transfers/drafts.rs) · [UI](crates/crangram-ui/tests/link_previews.rs) |
| Remove the last link in a draft | In v0.1.20 | A new link uses automatic placement after the saved draft loses its last link. | [Client](crates/crangram-client/tests/transfers/drafts.rs) |
| Sync a quoted reply draft | Partial | Chat and topic drafts retain the original conversation, message number and formatted excerpt after restart. The composer checks the selection before a [cross-chat reply](crates/crangram-client/tests/transfers/forwarding.rs) or a [local text reply](crates/crangram-client/tests/transfers/offline_composer/quoted.rs). Changes to the original text, protection or formatting preserve the draft. Uploads hide spoilers in the preview and recheck cached passages before sending. Two-device conflicts still need checks. | [Client](crates/crangram-client/tests/transfers/drafts.rs) · [Composer](crates/crangram-ui/tests/composer.rs) |
| Reply to a quote from another chat with a photo or original file | Tested | Choose Reply in… and Open composer. The picker keeps the source chat and selection. Existing reply drafts block replacement. The client checks the original formatting before submission and retry. | [Picker](crates/crangram-ui/tests/composer/file_picker.rs) · [Upload](crates/crangram-client/tests/transfers/forwarding/attachments.rs) |
| Send an edited photo with a quote from another chat | Tested | The editor keeps the caption, rotation and spoiler. A rejected quote leaves the edits open. Remove the quote to retry without it. The text draft stays intact. | [Editor](crates/crangram-ui/tests/media_editor.rs) · [Upload](crates/crangram-client/tests/transfers/forwarding/attachments/edited_and_albums.rs) |
| Send a photo album with a quote from another chat | Tested | One quote applies to the whole album. CranGram fetches the source after upload and compares the text and formatting. Deleting the source blocks delivery and keeps the photos until the sender removes the quote or cancels. | [Album](crates/crangram-ui/tests/album_composer.rs) · [Upload](crates/crangram-client/tests/transfers/forwarding/attachments/edited_and_albums.rs) |
| Restore a pending effect in a cloud draft | In v0.1.20 | Private drafts keep the effect when the text changes. The composer follows a newer effect choice from another device. The [draft cache](crates/crangram-client/src/storage/draft_cache/review.rs) now stores the selection for restart. This change needs device checks. | [Client](crates/crangram-client/tests/transfers/effects_dice_emoji.rs) · [UI](crates/crangram-ui/tests/effects_dice_emoji.rs) |
| Retry an offline text send | Partial | Text and [cross-chat replies](crates/crangram-client/tests/transfers/forwarding/recovery.rs) survive restart. The original link lets the user reopen a missing post. Retry checks the [selected text and formatting](crates/crangram-client/tests/transfers/offline_composer/quoted.rs) and current permissions. It keeps the request ID and newer drafts. Two-device checks remain open. | [Client](crates/crangram-client/tests/transfers/offline_composer.rs) |
| Accept a late acknowledgement | Tested | A delayed confirmation can resolve an unconfirmed send after restart. Dismissal removes only the chosen local copy. | [Client](crates/crangram-client/tests/transfers/offline_composer.rs) |
| Distinguish rejection from a lost receipt | Tested | A server rejection removes the pending retry. The composer explains when connectivity or chat permissions block Retry. | [Client](crates/crangram-client/tests/transfers/offline_composer.rs) |
| Resume an interrupted edit after restart | Partial | Resume edit restores formatted text or a caption on its original album tile or standalone attachment. The draft stays separate. A changed message or replacement photo blocks a stale edit. Scheduled edits use the original queue item. | [Restart tests](crates/crangram-client/tests/transfers/offline_composer/edits.rs) · [Composer](crates/crangram-ui/tests/composer.rs) |
| Resume a video or GIF after restart | Tested | Resume upload uses the original file ID and starts with the first part that Telegram has yet to acknowledge. The caption and video or animation attributes survive restart. | [Client](crates/crangram-client/tests/transfers/offline_composer/resume.rs) · [Composer](crates/crangram-ui/tests/composer.rs) |
| Retry a clip after a lost receipt | Tested | A second restart offers Retry after submission. The client reuses the identical request and message ID without uploading the clip again. | [Recovery](crates/crangram-client/tests/transfers/offline_composer/resume.rs) |
| Handle a missing or replaced clip | Tested | The client checks the file before retry or export. A missing clip disables both actions. The newer draft stays intact. | [Integrity](crates/crangram-client/tests/transfers/offline_composer/resume.rs) · [Controls](crates/crangram-ui/tests/composer.rs) |
| Resume a photo as a photo | Tested | Resume upload keeps the filename and caption. The retry preserves photo mode or Send as File across two restarts. | [Client](crates/crangram-client/tests/transfers/offline_composer/resume.rs) |
| Resume an audio file as a track | Tested | A music file retains its original name and audio attributes. The retry sends the same track without creating a voice note. | [Client](crates/crangram-client/tests/transfers/offline_composer/resume.rs) |
| Restore the media bubble after confirmation | Tested | The pending file card offers recovery actions. The receipt restores the image or track using the verified cache entry. | [Client](crates/crangram-client/tests/transfers/offline_composer/resume.rs) |
| Retry an album after a disconnect | Tested | The composer distinguishes an interrupted upload from an unconfirmed submission. A manual retry of an unchanged unpaid album reuses each message ID even after restart. A partial receipt keeps the whole album. | [Client](crates/crangram-client/tests/transfers/album_composer.rs) · [Composer](crates/crangram-ui/tests/album_composer.rs) |
| Edit an unconfirmed album | Tested | A changed caption starts a new submission. The original IDs only apply to the same items and send options. | [Client](crates/crangram-client/tests/transfers/album_composer.rs) |
| Retry a scheduled album in a topic | Tested | The warning points to scheduled messages. A manual retry after restart preserves the delivery time and message IDs. The original topic keeps the selected quote. | [Client](crates/crangram-client/tests/transfers/album_composer.rs) |
| Reopen an interrupted album after restart | Tested | The original chat or topic opens the paused album. The client verifies every file before it restores the order, captions and spoilers. The upload starts again only on Send. | [Client](crates/crangram-client/tests/transfers/album_composer.rs) |
| Keep a paused album for later or discard it | Tested | Keep for later saves caption edits and returns to the chat. Discard removes the local files. The client isolates albums by account and removes them on logout. | [Composer](crates/crangram-ui/tests/album_composer.rs) · [Storage](crates/crangram-client/tests/transfers/album_composer.rs) |
| Review an interrupted paid album | Tested | A restart restores the attachments. The client requires a new price review before another payment. | [Client](crates/crangram-client/tests/transfers/contact_policy.rs) |
| Recover an interrupted upload | Partial | [Resume upload](crates/crangram-client/tests/transfers/offline_composer/resume.rs) checks the cached document and resumes at the first unconfirmed part. A [lost receipt](crates/crangram-client/tests/transfers/offline_composer/document.rs) keeps the original request ID. The [composer](crates/crangram-ui/tests/composer.rs) offers separate actions for these states. [Recorded notes](crates/crangram-client/tests/transfers/voice_recorder.rs) keep the packed voice waveform or circular video dimensions through both retries. Recovery excludes one-time media and secret chats. The client can restore [missing parts](https://core.telegram.org/api/files). [Quoted photos and files](crates/crangram-client/tests/transfers/forwarding/attachments.rs) retain the original selection across a restart. A retry checks the source text and formatting before uploading or resending. Albums restart from the original files. [Scheduled photos and files](crates/crangram-ui/src/scheduled_view.rs) appear separately in the original queue after interruption. Resume keeps the delivery condition. Change time keeps the repeat interval. A missing schedule receipt still requires a check of Telegram’s queue. Edited media and alternate senders still need the original session. | [Client](crates/crangram-client/tests/transfers/offline_composer/repair.rs) |

</details>

### Scheduled messages and reminders

<details>
<summary>16 checks · M09 G02</summary>

[Scheduled messages](https://core.telegram.org/api/scheduled-messages) · [Recurring messages](https://telegram.org/blog/live-stories-gift-auctions)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Stage a delivery time | Tested | The calendar waits for Send before submission. The composer saves the draft before dispatch. A scheduled send requests a cloud clear only for its own draft. A late receipt keeps [retyped or reformatted text](crates/crangram-client/tests/transfers/topic_actions.rs). A rejected schedule keeps the [selected effect](crates/crangram-client/tests/transfers/effects_dice_emoji.rs). | [UI](crates/crangram-ui/tests/scheduled_outbox.rs) |
| Send when a contact returns online | Tested | The option requires a private human chat with visible presence. | [Client](crates/crangram-client/tests/scheduled.rs) |
| Wait for server confirmation | Tested | CranGram checks the chat, topic, delivery time and repeat interval. Telegram's [message ID mappings](https://core.telegram.org/constructor/updateMessageID) must match the request when present. A live send must fit [Telegram's immediate delivery rules](https://core.telegram.org/api/scheduled-messages). | [Text and files](crates/crangram-client/tests/transfers/recurring.rs) · [Albums](crates/crangram-client/tests/transfers/album_composer.rs) |
| Keep scheduled messages out of live history | Tested | The client separates scheduled link previews from live posts. | [Client](crates/crangram-client/tests/transfers/link_previews.rs) |
| Reschedule a message | Tested | Editing starts at the existing timestamp and preserves the queue ID. The queue and editor show the forum topic and [reply excerpt](https://core.telegram.org/constructor/messageReplyHeader). Previews conceal spoilers. | [UI](crates/crangram-ui/tests/scheduled_outbox.rs) |
| Edit queued text or captions | Tested | The editor keeps rejected text and newer typing after a late confirmation. A server edit in the same topic prompts review before a separate Save. Restart offers a manual retry on the same revision. A conflicting saved edit allows copy or local discard. | [Restart](crates/crangram-client/tests/transfers/outbox_edits.rs) · [UI](crates/crangram-ui/tests/scheduled_outbox.rs) |
| Send now or delete | Tested | The client checks the reviewed row again for both actions and rescheduling. A changed quote or topic invalidates the confirmation even if [Telegram reuses the ID](https://core.telegram.org/api/scheduled-messages#manipulating-the-schedule-queue). | [UI](crates/crangram-ui/tests/scheduled_outbox.rs) |
| Recover a failed scheduled queue | Tested | The queue offers refresh and blocks destructive actions until ready. | [UI](crates/crangram-ui/tests/scheduled_outbox.rs) |
| Create or change a repeating schedule | Partial | Premium users can set or change seven intervals for text or one attachment. Once stops repeats and keeps the next delivery. The queue checks the time and interval against refreshed history. Live renewals still need checks. | [UI](crates/crangram-ui/tests/scheduled_outbox.rs) [Client](crates/crangram-client/tests/transfers/recurring.rs) |
| Schedule a photo or video album | In v0.1.20 | The picker converts a local time to a UTC timestamp. Only Schedule Album submits it. Clear restores immediate delivery. | [Telegram](https://core.telegram.org/method/messages.sendMultiMedia) · [UI](crates/crangram-ui/tests/album_composer.rs) |
| Queue an album for a contact’s return | In v0.1.20 | Eligible private chats offer When online. The client checks eligibility again after upload. | [UI](crates/crangram-ui/tests/album_composer.rs) · [Client](crates/crangram-client/tests/transfers/album_composer.rs) |
| Retry an unconfirmed album | In v0.1.20 | The client keeps the photos and date until Telegram confirms each item in the original thread. Check the queue before retrying. | [Client](crates/crangram-client/tests/transfers/album_composer.rs) |
| Schedule a new single attachment | Partial | Photos, files, edited images and recorded notes keep their delivery time through upload. The [voice recorder](crates/crangram-ui/src/message_view/voice_delivery.rs) supports reminders, repeat schedules and eligible online delivery. An expired time keeps the recording for another attempt. The [outbox](crates/crangram-client/tests/transfers/offline_composer/resume.rs) offers manual retry after a rejected upload. An uncertain reply never enables replay. Telegram confirmations and device delivery still need a live check. | [Picker](crates/crangram-ui/tests/composer/file_picker.rs) [Editor](crates/crangram-ui/tests/media_editor.rs) [Video note](crates/crangram-ui/tests/voice_recorder.rs) [Upload](crates/crangram-client/tests/transfers/offline_composer/media.rs) |
| Pick a delivery time in the local time zone | Tested | The picker and outbox show the UTC offset at delivery. The client sends the corresponding Unix timestamp. | [UI](crates/crangram-ui/tests/schedule_local.rs) |
| Schedule across a time zone change | Device | CranGram stores the delivery offset when this device first sees a queued time. The picker can keep the original instant or the same clock time after a restart. A changed delivery replaces the saved offset. Verify both choices and the repeat interval on a device. | [Picker](crates/crangram-ui/src/schedule_picker.rs) · [Client](crates/crangram-client/src/client/scheduled.rs) · [Clock fixture](crates/crangram-ui/tests/schedule_local.rs) |
| Set a reminder in Saved Messages | Partial | The picker and queue identify reminders by account. A live delivery can alert once without increasing the unread count. Background delivery still needs a device check. | [UI](crates/crangram-ui/tests/scheduled_outbox.rs) [Alerts](crates/crangram-client/tests/transfers/notifications.rs) [Telegram](https://telegram.org/blog/scheduled-reminders-themes) |

</details>

### Polls and quizzes

<details>
<summary>16 checks · M10</summary>

[Polls](https://core.telegram.org/api/poll) · [Poll settings](https://telegram.org/blog/ai-editor-mighty-polls-and-more) · [Option links](https://telegram.org/blog/watch-apps-and-more) · [Vote times](https://telegram.org/blog/member-tags-disable-sharing-and-more)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Create an anonymous or public poll | Tested | The client validates questions and options. | [Client](crates/crangram-client/tests/transfers/polls.rs) |
| Submit several choices | Tested | The vote includes all selected answers. | [UI](crates/crangram-ui/tests/schedule_saved_polls.rs) |
| Create a quiz and show an explanation | Tested | An answered quiz shows the explanation and hides retraction. | [UI](crates/crangram-ui/tests/schedule_saved_polls.rs) |
| Filter a public voter list | Tested | The client pages voters by option and refuses anonymous lists. | [Client](crates/crangram-client/tests/transfers/polls.rs) |
| Close a poll and refresh results | Tested | The client preserves rich entities and handles errors. | [Client](crates/crangram-client/tests/transfers/polls.rs) |
| Choose several correct quiz answers | Tested | The composer encodes multi-correct quizzes and voters pick multiple answers before submitting. | [Client](crates/crangram-client/tests/transfers/polls.rs) · [UI](crates/crangram-ui/tests/schedule_saved_polls.rs) |
| Add media to a question or answer | Tested | The composer keeps a file with its question, answer or explanation. A rejected submission keeps the draft. The client resumes interrupted media uploads. Poll cards display the previews. The latest picker and reconnect changes still need device checks. | [Client](crates/crangram-client/tests/transfers/polls.rs) · [UI](crates/crangram-ui/tests/schedule_saved_polls.rs) |
| Write a separate poll description | Tested | The composer sends Markdown poll descriptions as the message caption with entities. | [Client](crates/crangram-client/tests/transfers/polls.rs) · [UI](crates/crangram-ui/tests/schedule_saved_polls.rs) |
| Set a time limit | Tested | The composer encodes auto-close periods and lets Telegram enforce the server upper bound. | [Client](crates/crangram-client/tests/transfers/polls.rs) · [UI](crates/crangram-ui/tests/schedule_saved_polls.rs) |
| Shuffle choices for each voter | Tested | Authoring encodes `shuffle_answers` on `Poll`; Telegram shuffles answer order per voter. | [Client](crates/crangram-client/tests/transfers/polls.rs) · [UI](crates/crangram-ui/tests/schedule_saved_polls.rs) |
| Set a revoting policy | Tested | Authoring sets `revoting_disabled` and `hide_results_until_close`, and the poll view enforces both during voting. | [Client](crates/crangram-client/tests/transfers/polls.rs) · [UI](crates/crangram-ui/tests/schedule_saved_polls.rs) |
| Allow new choices after publication | Tested | Authoring sets `open_answers` on non-quiz polls, and participants can append new options live via `messages.addPollAnswer`. | [Client](crates/crangram-client/tests/transfers/polls.rs) · [UI](crates/crangram-ui/tests/schedule_saved_polls.rs) |
| Read vote times in the voter list | Tested | Public voter rows format each `MessagePeerVote` timestamp beside voter details. | [Client](crates/crangram-client/tests/transfers/polls.rs) · [UI](crates/crangram-ui/tests/schedule_saved_polls.rs) |
| Follow a link inside a poll option | Tested | Tapping a link span inside a poll option opens the URL or Telegram link without casting or toggling a vote; tapping non-link option text still votes. | [UI](crates/crangram-ui/tests/parity_wave2.rs) |
| Inspect past polls in the chat profile | Tested | Chat info includes a dedicated `Polls` shared-media tab backed by `InputMessagesFilterPoll` (`SharedMediaTab::Polls`) showing poll questions, vote totals, quiz/closed status, and direct jump back to the source message. | [UI](crates/crangram-ui/tests/downloads_gallery_polls.rs) · [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| Receive a visible-vote alert | Tested | Configures creator poll-vote alert audience (`Off`, `Contacts`, `Everyone`) via `account.getReactionsNotifySettings` / `account.setReactionsNotifySettings` while preserving anonymous poll privacy. | [Client](crates/crangram-client/tests/transfers/parity_wave2.rs) · [UI](crates/crangram-ui/tests/parity_wave2.rs) |

</details>

### Checklists and shared tasks

<details>
<summary>8 checks · B06</summary>

[Checklists](https://core.telegram.org/api/todo) · [Collaborative lists](https://telegram.org/blog/checklists-suggested-posts)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Compose a checklist | Tested | The composer validates the draft and dispatches creation. | [UI](crates/crangram-ui/tests/checklists.rs) |
| Complete a task | Tested | The card toggles progress when the viewer has permission. | [UI](crates/crangram-ui/tests/checklists.rs) |
| Append items or edit a list | Tested | The client rejects a stale edit after a concurrent append. | [Client](crates/crangram-client/tests/transfers/checklists.rs) |
| Respect owner-only editing | Tested | A read-only card hides editing and blocks toggles. | [UI](crates/crangram-ui/tests/checklists.rs) |
| Read completion without a font glyph | In v0.1.20 | The shared checkbox draws the mark without a font glyph. | [PR #129](https://github.com/samoylenkodmitry/crangram/pull/129) |
| Assign and reassign a task | Tested | Checklist items open a chat-member picker to assign, reassign, or unassign task owners via `messages.editMessage` with assignment badges and confirmation notices. | [Client](crates/crangram-client/tests/transfers/parity_wave3a.rs), [UI](crates/crangram-ui/tests/parity_wave3a.rs) |
| Reply to one checklist item | Tested | Per-task Reply sends `inputReplyToMessage.todo_item_id` and dynamically resolves the linked task by stable ID even after checklist tasks are reordered. | [Client](crates/crangram-client/tests/transfers/parity_wave3a.rs), [UI](crates/crangram-ui/tests/parity_wave3a.rs) |
| Publish a checklist with an eligible account | Eligibility | An offline create command cannot confirm subscription entitlement. | [Client](crates/crangram-client/tests/transfers/checklists.rs) |

</details>

### Reactions and effects

<details>
<summary>14 checks · M06 C08</summary>

[Reactions](https://core.telegram.org/api/reactions) · [Effects](https://core.telegram.org/api/effects) · [Animated emojis](https://core.telegram.org/api/animated-emojis) · [Dice](https://core.telegram.org/api/dice) · [Free and Premium effects](https://telegram.org/blog/message-effects-and-more)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Choose a default quick reaction | Tested | Settings loads available reactions and saves a choice. | [UI](crates/crangram-ui/tests/reactions.rs) |
| Respect the chat reaction policy | Tested | The quick row and expanded picker omit disallowed choices. | [UI](crates/crangram-ui/tests/reactions.rs) · [Client](crates/crangram-client/tests/transfers/reactions.rs) |
| Inspect who reacted | Tested | The panel filters and pages results and opens profiles. | [UI](crates/crangram-ui/tests/reactions.rs) |
| Double tap a bubble for a quick reaction | Tested | A double tap toggles the default reaction without opening the message menu. | [UI](crates/crangram-ui/tests/cranpose_native_parity.rs) · [#140](https://github.com/samoylenkodmitry/crangram/pull/140) |
| Animate the reaction above a bubble | Tested | Reaction bursts animate a radial sparkle ring, scale pop, and float lift above the bubble on Cranpose Canvas and respect reduce-motion. | [UI](crates/crangram-ui/tests/effects_dice_emoji.rs) |
| Attach an eligible effect to a private message | Tested | The picker arms a selection. The client checks the free or Premium flag. | [UI](crates/crangram-ui/tests/effects_dice_emoji.rs) · [Client](crates/crangram-client/tests/transfers/effects_dice_emoji.rs) |
| Choose effects by holding Send | In v0.1.20 | A long press opens Effects for a private text draft. A choice returns to the composer. The user taps Send separately. | [UI](crates/crangram-ui/tests/effects_dice_emoji.rs) · [Telegram](https://telegram.org/blog/message-effects-and-more) |
| Send a photo or video with a message effect | In v0.1.21 | Hold Send in the private media editor or tap Add message effect. A retry after a lost receipt keeps the same upload and effect. The text draft retains its own choice. Live delivery needs verification. | [Telegram](https://core.telegram.org/method/messages.sendMedia) · [UI](crates/crangram-ui/tests/media_editor.rs) · [Client](crates/crangram-client/tests/transfers/offline_composer/media_effect.rs) |
| Send a private album with a message effect | In v0.1.20 | Hold Send Album or tap Add message effect. The album keeps its own choice on retry. The text draft retains its effect. | [Telegram](https://core.telegram.org/method/messages.sendMultiMedia) · [UI](crates/crangram-ui/tests/album_composer.rs) · [Client](crates/crangram-client/tests/transfers/album_composer.rs) |
| Watch an effect when opening a chat | In v0.1.20 | The first read of new private messages plays the newest incoming effect. Old history stays quiet. The sender sees the effect on immediate send. | [UI](crates/crangram-ui/tests/effects_dice_emoji.rs) · [Client](crates/crangram-client/tests/transfers/effects_dice_emoji.rs) |
| Replay a received effect | In v0.1.20 | The icon beside the time replays the Telegram animation. Reduced motion skips the download. Real-device rendering still needs a check. | [UI](crates/crangram-ui/tests/effects_dice_emoji.rs) · [Client](crates/crangram-client/tests/transfers/effects_dice_emoji.rs) |
| Play synchronized interactive emoji | Tested | Standalone interactive emoji send `sendMessageEmojiInteraction` / `sendMessageEmojiInteractionSeen`, track repeated taps for both participants, and honor `reduce_motion`. | [Client](crates/crangram-client/tests/transfers/parity_wave3a.rs), [UI](crates/crangram-ui/tests/parity_wave3a.rs) |
| Roll dice or send an interactive game emoji | Tested | The client sends the request and decodes the server outcome. | [Client](crates/crangram-client/tests/transfers/effects_dice_emoji.rs) |
| Watch a roll settle on the server result | Tested | Interactive dice, darts, basketball, football, bowling, and 3-reel slots animate on the Cranpose frame clock before settling onto Telegram's server outcome, with tap-to-replay and reduce-motion support. | [UI](crates/crangram-ui/tests/effects_dice_emoji.rs) |

</details>

### Stickers and GIFs

<details>
<summary>17 checks · B08 C07 C08</summary>

[Stickers](https://core.telegram.org/api/stickers) · [GIFs](https://core.telegram.org/api/gifs) · [Custom emoji](https://core.telegram.org/api/custom-emoji) · [Emoji categories](https://core.telegram.org/api/emoji-categories) · [GIF search](https://telegram.org/blog/communities-editor-invisible-messages)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Send a static sticker | Tested | The expression picker loads and sends a sticker. | [UI](crates/crangram-ui/tests/stickers_gifs_topics.rs) |
| Find stickers by keyword or category | Tested | Language changes and incremental updates refresh suggestions. | [UI](crates/crangram-ui/tests/emoji_suggestions.rs) · [Client](crates/crangram-client/tests/transfers/emoji_suggestions.rs) |
| Discover and install sets | Tested | The pack manager offers discovery and installation. | [UI](crates/crangram-ui/tests/stickers_gifs_catalog.rs) |
| Reorder or remove packs | Tested | Client coverage includes reorder and uninstall. | [Client](crates/crangram-client/tests/transfers/stickers_gifs.rs) |
| Manage recent and favorite stickers | Tested | The catalog keeps these choices separate. | [UI](crates/crangram-ui/tests/stickers_gifs_catalog.rs) |
| Create a pack from existing media | Tested | The form validates the pack and the client handles creation. | [UI](crates/crangram-ui/tests/stickers_gifs_catalog.rs) · [Client](crates/crangram-client/tests/transfers/stickers_gifs.rs) |
| Cut a sticker out of a photo | Tested | The pack creator decodes PNG, JPEG, WebP, BMP, GIF, and platform-supported photos via Cranpose `rememberAsyncImage`, cuts out exterior backgrounds (preserving enclosed highlights), adds an anti-aliased white outline, previews on a checkerboard, and exports exact 512px transparent PNG stickers. The picker reports file errors and blocks creation while a replacement loads. Device checks remain open. | [UI](crates/crangram-ui/tests/sticker_cutout.rs) · [Client](crates/crangram-client/tests/sticker_cutout.rs) |
| Animate TGS vector stickers | In v0.1.20 | The sticker card renders a Lottie animation for supported TGS files. Other files keep a fallback. | [UI](crates/crangram-ui/tests/cranpose_native_parity.rs) · [#140](https://github.com/samoylenkodmitry/crangram/pull/140) |
| Play transparent video stickers | Tested | Auto-downloads `video/webm` stickers (`<= 512 KiB`), demuxes Matroska `BlockAdditions` (`AddID=1`) VP9 color + alpha streams in pure Rust (`filmcraft-vp9`) across all platforms including CranOS, and loops transparent RGBA frames on a GPU canvas while honoring reduced motion. | [Client](crates/crangram-client/tests/webm_sticker.rs) · [UI](crates/crangram-ui/tests/webm_sticker.rs) |
| Search and install custom emoji packs | Tested | Featured and Installed have separate lists. Search reaches every returned pack. A new query removes stale actions and ignores late replies. | [UI](crates/crangram-ui/tests/effects_dice_emoji.rs) · [Client](crates/crangram-client/tests/transfers/effects_dice_emoji.rs) |
| Render a custom emoji inside text | Tested | Downloads animated `.tgs` Lottie and transparent `.webm` VP9+alpha custom emoji documents (with immediate stripped-thumb fallback) and renders live inline animations via Cranpose `BasicTextWithInlineContent` (`LottieAnimation` + `WebmStickerCanvas`), preserving edits. | [UI](crates/crangram-ui/tests/media_spoilers_read_emoji.rs) · [Edits](crates/crangram-client/tests/transfers/outbox_edits.rs) |
| Search additional GIF pages | Tested | The catalog supports inline search, pagination and send. | [UI](crates/crangram-ui/tests/stickers_gifs_catalog.rs) |
| Save and remove GIFs | Tested | The GIF tab dispatches both operations. | [UI](crates/crangram-ui/tests/stickers_gifs_catalog.rs) · [Client](crates/crangram-client/tests/transfers/stickers_gifs.rs) |
| Load GIF content from a previous run | Tested | The client reads cached content from the blob store. | [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| Play a GIF as data arrives | In v0.1.20 | Cloud [MP4 animations](https://telegram.org/blog/gif-revolution) share the download. [Cranpose #4057](https://github.com/samoylenkodmitry/Cranpose/pull/4057) paces silent video so the next picture appears before the missing tail arrives. Spoilers wait for a tap. The player keeps its frame when the download finishes. Other formats still need the whole file. | [Client](crates/crangram-client/tests/transfers/downloads.rs) · [UI](crates/crangram-ui/tests/media_playback.rs) |
| Edit a GIF caption or spoiler before sending | Tested | The editor sends the original Telegram animation with a formatted caption, caption position and spoiler choice. It keeps the edits if the GIF disappears from the picker before submission. Frame cropping and drawing remain unavailable. | [Client](crates/crangram-client/tests/transfers/stickers_gifs.rs) · [Editor](crates/crangram-ui/tests/stickers_gifs_catalog.rs) |
| Choose a GIF with no preview | Tested | Saved GIFs and search results with an original document support caption edits in cloud chats. A missing thumbnail shows a notice. Inline results without a document keep their normal send action. | [Picker](crates/crangram-ui/tests/stickers_gifs_catalog.rs) |

</details>

### Photos and the media editor

<details>
<summary>22 checks · M01 M02 A13</summary>

[Files](https://core.telegram.org/api/files) · [HD photos](https://telegram.org/blog/direct-to-channel-trim-voice-and-more) · [Live photos](https://telegram.org/blog/ai-editor-mighty-polls-and-more)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Send an album to a forum topic | In v0.1.20 | A named topic keeps its root through uploads. General and All messages use the main history. | [Client](crates/crangram-client/tests/transfers/album_composer.rs) |
| Attach an album to a reply or a comment | In v0.1.20 | The album keeps the selected excerpt and offset. A comment uses the linked group and the forwarded post. CranGram [checks the original](crates/crangram-client/src/client/album_composer/quote.rs) once after upload. Removed, protected or changed passages keep the files in the composer. Verify edits on another device. | [UI](crates/crangram-ui/tests/composer/file_picker.rs) · [Comments](crates/crangram-client/tests/transfers/comments.rs) |
| Reach Remove and Send Album on a narrow phone | In v0.1.20 | Item controls wrap. Send stays visible while the list scrolls. | [UI](crates/crangram-ui/tests/album_composer.rs) |
| Choose an original file for a [media group](https://core.telegram.org/api/files) | Tested | The system picker adds an image as a document with the original filename and bytes. The sender can review the selection before upload. | [Picker](crates/crangram-ui/tests/composer/file_picker.rs) |
| Group original documents | Tested | The editor supports per-file captions and reordering. It keeps documents separate from photo and video groups. The client rejects a mixed selection. | [UI](crates/crangram-ui/tests/album_composer.rs) · [Client](crates/crangram-client/tests/transfers/contact_policy.rs) |
| Reorder a mixed album | Tested | The composer preserves per-item captions and order. | [UI](crates/crangram-ui/tests/album_composer.rs) · [Client](crates/crangram-client/tests/transfers/album_composer.rs) |
| Reject an unsupported album | Tested | The client validates media types and item limits. It rejects secret chat albums. | [Client](crates/crangram-client/tests/transfers/album_composer.rs) |
| Display grouped photos together | Tested | Consecutive photos with a group ID share a bubble. | [UI](crates/crangram-ui/tests/albums_and_info.rs) |
| Crop and rotate before sending | Tested | The editor applies preset crops and rotations. | [UI](crates/crangram-ui/tests/media_editor.rs) · [Client](crates/crangram-client/tests/transfers/media_editor.rs) |
| Draw over an image | Tested | The editor includes drawing changes in the send request. | [UI](crates/crangram-ui/tests/media_editor.rs) |
| Move the caption above media | Tested | The outgoing request preserves the placement flag. | [Client](crates/crangram-client/tests/transfers/media_editor.rs) |
| Send a photo as an original file | Tested | The uncompressed path retains the original bytes. | [Client](crates/crangram-client/tests/transfers/media_editor.rs) |
| Choose a higher quality photo | Partial | The [editor shortcut](crates/crangram-ui/tests/media_editor.rs) switches between HD and standard photo quality. Offline uploads keep the long edge within 2560 or 1280 pixels without upscaling. Check dimensions after delivery on a device. | [Client](crates/crangram-client/tests/transfers/media_editor.rs) |
| Adjust a crop manually | In v0.1.20 | Freeform corner and pan handles adjust the normalized crop frame alongside presets. | [Client](crates/crangram-client/tests/transfers/media_editor.rs) · [UI](crates/crangram-ui/tests/media_editor.rs) |
| Adjust exposure, color and blur | In v0.1.20 | Pure-Rust exposure, contrast, saturation, warmth and separable blur bake into edited photos. | [Client](crates/crangram-client/tests/transfers/media_editor.rs) · [UI](crates/crangram-ui/tests/media_editor.rs) |
| Add text, arrows or stickers to media | In v0.1.20 | Movable text labels, arrows and sticker badges reposition on the preview and rasterize into output. | [Client](crates/crangram-client/tests/transfers/media_editor.rs) · [UI](crates/crangram-ui/tests/media_editor.rs) |
| Mark outgoing media as a spoiler | Tested | The editor sets the spoiler flag. | [Client](crates/crangram-client/tests/transfers/media_editor.rs) |
| Reveal a received media spoiler by tapping | In v0.1.20 | The first tap uncovers only the selected photo or video. The viewer stays closed until a second tap. Adjacent gallery pages and thumbnails conceal spoilers until reveal. A replacement image gets its own cover. | [UI](crates/crangram-ui/tests/media_spoilers_read_emoji.rs) · [Client](crates/crangram-client/tests/transfers/rich_documents.rs) |
| Send a Live or Motion Photo | Partial | Still mode opens the full-screen gallery. Save and Share require the full image. The editor pairs a photo with a selected MP4. The client checks the video track and uploads it before the photo. Rejected clips stop the send. The [receiver](crates/crangram-ui/tests/parity_wave3b.rs) requests motion separately after reveal. Cranpose plays the clip once or in a loop. Check playback on phones and automatic capture of motion pairs. | [Client](crates/crangram-client/tests/transfers/parity_wave3b.rs) · [Editor](crates/crangram-ui/tests/media_editor.rs) |
| Trim or recompress a video | Tested | Choose **Edit photo or video** in Attach to select a video. The editor trims MP4 at keyframes with synchronized audio. H.264 recompression offers Original, High, Standard and Compact. Check the native file filters on devices. | [Client](crates/crangram-client/tests/transfers/media_editor.rs) · [UI](crates/crangram-ui/tests/media_editor.rs) |
| Mute a video to make a GIF | In v0.1.20 | Mute as GIF copies only the H.264 video samples into a new MP4. The upload omits the audio bytes. The editor rejects fragmented MP4 and unsupported codecs. | [Client](crates/crangram-client/tests/transfers/media_editor.rs) · [UI](crates/crangram-ui/tests/media_editor.rs) |
| Pick a video cover frame | Tested | Choose a cover timestamp (`video_timestamp`), jump to probed keyframes, or pick a custom cover photo uploaded via `messages.uploadMedia` (`video_cover` + `thumb`). | [Client](crates/crangram-client/tests/transfers/media_editor.rs) · [UI](crates/crangram-ui/tests/media_editor.rs) |

</details>

### Full-screen viewer and disappearing media

<details>
<summary>12 checks · M21 A13 X03</summary>

[Files](https://core.telegram.org/api/files) · [Content protection](https://core.telegram.org/api/content-protection) · [Clients and source](https://telegram.org/apps)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Browse photos in one conversation | Tested | The gallery navigates, saves and closes. | [UI](crates/crangram-ui/tests/ux_gallery_profiles.rs) |
| Load the full photo | Tested | Client coverage checks complete media and validates the original during handoff. | [Client](crates/crangram-client/tests/transfers/photos.rs) |
| Pinch without paging the gallery | Tested | Two fingers zoom the active photo. | [UI](crates/crangram-ui/tests/ux_gallery_profiles.rs) |
| Double tap at screen pixel density | Tested | Source pixels map to device pixels on a high-density screen. | [UI](crates/crangram-ui/tests/ux_gallery_profiles.rs) |
| Pan a zoomed original to every corner | Device | Verify edge clamping and the transition back to swipe navigation on phones. | [UI](crates/crangram-ui/tests/ux_gallery_profiles.rs) |
| Keep the selected image during updates | Tested | History changes preserve the visible item. Deletion revokes an open menu. | [UI](crates/crangram-ui/tests/ux_gallery_profiles.rs) |
| Authorize sharing of the current original | Tested | The platform handoff checks the active conversation and photo. | [Client](crates/crangram-client/tests/transfers/photos.rs) |
| Close one-time media after remote deletion | Device | The client closes the viewer on deletion. The client saves the chat and message IDs before revealing the media. A restart keeps local and remote expiry across older history pages. Signing out removes the account’s receipts. [Retry](crates/crangram-ui/tests/ephemeral_media.rs) reopens a failed download in the same viewer. Check lock timing and expiry on two devices. | [Viewer](crates/crangram-client/src/client/ephemeral_media.rs) |
| View a one-time photo | Tested | The private picker preserves View Once and 1 to 30 second timers. Saved Messages and bot chats exclude disappearing photos and voice notes. It hides ordinary uploads while expiry is active. The viewer decodes photos outside the shared image cache. The client blocks disk caching and export. | [Picker](crates/crangram-ui/tests/composer/file_picker.rs) [Client](crates/crangram-client/tests/transfers/ephemeral_media.rs) |
| Expire a timed photo | Tested | Expired media cannot reopen in the viewer. | [UI](crates/crangram-ui/tests/ephemeral_media.rs) |
| Play a voice or video note once | Tested | [Cranpose #4172](https://github.com/samoylenkodmitry/Cranpose/pull/4172) handles interruptions without publishing the private recording to system controls. Playback pauses an active voice draft and keeps the [music queue](crates/crangram-ui/tests/audio_queue.rs). A call cancels an unopened transfer before the read receipt. An open note pauses until the user resumes it. Playback completion expires the message. Device playback still needs confirmation. | [UI](crates/crangram-ui/tests/ephemeral_media.rs) [Client](crates/crangram-client/tests/transfers/ephemeral_media.rs) |
| Rotate while viewing disappearing media | Device | Verify backgrounding and capture protection without reopening a consumed item. | [UI](crates/crangram-ui/tests/ephemeral_media.rs) |

</details>

### Audio player and voice notes

<details>
<summary>18 checks · M14 M16 C04 C06</summary>

[Transcribe](https://core.telegram.org/api/transcribe) · [Playlists](https://telegram.org/blog/pinned-messages-locations-playlists) · [Voice trimming](https://telegram.org/blog/direct-to-channel-trim-voice-and-more)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Keep a track available across chats | Tested | A cached track opens the persistent player bar. The bar and message can retry a failed track at the interrupted position with [Cranpose playback](https://github.com/samoylenkodmitry/Cranpose/pull/4187). This retry path still needs a device check. | [UI](crates/crangram-ui/tests/media_playback.rs) |
| Play before download completes | Tested | Playback can start while the client fetches later parts. | [UI](crates/crangram-ui/tests/media_playback.rs) |
| Open the audio queue | Tested | The main menu reopens saved queues. The [queue sheet](crates/crangram-ui/src/audio_queue_sheet.rs) can filter songs by title and artist. The [player](crates/crangram-ui/src/presentation/media_player_view_model.rs) keeps the selected song in long chats. Check both additions on a device. [Track recovery](crates/crangram-client/src/client/downloads/restore.rs) checks the source message after restart. | [UI](crates/crangram-ui/tests/audio_queue.rs) |
| Shuffle the queue | Tested | The [playlist](crates/crangram-client/src/audio_queue.rs) offers shuffle and [reverse order](https://github.com/DrKLO/Telegram/blob/master/TMessagesProj/src/main/java/org/telegram/ui/Components/AudioPlayerAlert.java#L731-L749). Changing order keeps the current song. The current track keeps its saved order after a voice note or restart. Reverse order and shuffle recovery have source checks only. | [UI](crates/crangram-ui/tests/audio_queue.rs) |
| Change repeat mode | Tested | The player cycles repeat options. | [UI](crates/crangram-ui/tests/audio_queue.rs) · [Client](crates/crangram-client/tests/audio_queue.rs) |
| Restore the playback queue | Tested | The client excludes secret history from storage. Comment tracks share a thread queue. Starting a queued track stops the current voice note. The [message card](crates/crangram-ui/src/media_cards.rs) follows Cranpose pause and resume events. These changes need device checks. | [Client](crates/crangram-client/tests/audio_queue.rs) |
| Use previous and next on a small phone | In v0.1.20 | The queue sheet keeps transport actions separate from its scrolling list. The narrow test reaches track 12 and removes an entry. | [#135](https://github.com/samoylenkodmitry/crangram/pull/135) · [UI](crates/crangram-ui/tests/audio_queue.rs) |
| Jump from the current track to its source | Tested | A tap on the player title opens the current track’s message after a chat switch or a skip. A playing comment stays in its thread. Missing messages leave the current chat open. | [Player](crates/crangram-ui/tests/audio_queue.rs) · [Comments](crates/crangram-ui/tests/discussion.rs) · [Client](crates/crangram-client/tests/transfers/extended_profile.rs) |
| Show album art in system media controls | Tested | The global audio player extracts embedded cover art from MP3 ID3v2 (`APIC`/`PIC`), MP4/M4A (`covr`), and FLAC (`PICTURE`) headers and publishes a neutral fallback PNG cover when missing via Cranpose `MediaMetadata::artwork`. | [UI](crates/crangram-ui/tests/power_night_media_markdown.rs) |
| Continue audio with the screen locked | Device | Cranpose receives metadata and a background work request. The [voice player](crates/crangram-client/src/media.rs) keeps the heard position during manual pause and short interruptions. A focus gain resumes only a note paused by transient focus loss. An in-app call pauses voice messages and cancels pending seeks. A [Resume action](crates/crangram-ui/src/media_player.rs) restores the interrupted song after the call. These regressions have not run. A private note prevents an earlier voice message from restarting. Check phone calls, navigation prompts and headset removal on hardware. | [Code](https://github.com/samoylenkodmitry/crangram/blob/v0.1.20/crates/crangram-ui/src/media_player.rs#L87) |
| Lock a voice recording hands free | Tested | The bar supports lock, pause and resume. A paused note accepts a silent send or a schedule. Voice replies carry the selected excerpt into an upload. | [UI](crates/crangram-ui/tests/voice_recorder.rs) |
| Preview or discard before sending | Tested | The preview follows taps and drags on the waveform. Cranpose sends one seek when the gesture finishes. Users can discard a paused draft without disconnecting the call microphone. | [UI](crates/crangram-ui/tests/voice_recorder.rs) · [Client](crates/crangram-client/tests/transfers/voice_recorder.rs) |
| Trim the start and end of a voice note | Tested | The start and end sliders show time from the recorded samples. Each adjustment button moves the cut by 0.1 seconds. Preview and encoding use the same sample range. Resume appends after the selection. Reset all restores earlier cuts without losing later speech. | [Client](crates/crangram-client/tests/transfers/parity_wave3a.rs), [UI](crates/crangram-ui/tests/parity_wave3a.rs) |
| Change voice playback speed | Tested | The speed control cycles between 1×, 1.5× and 2×. A waveform drag seeks once. On an unopened note, the waveform selects a start time before Play. | [UI](crates/crangram-ui/tests/media_playback.rs) |
| Jump to a voice timestamp in a reply | Tested | The action waits for the original note and seeks once. | [UI](crates/crangram-ui/tests/media_playback.rs) · [Client](crates/crangram-client/tests/media_time.rs) |
| Cancel a pending timestamp jump | Tested | Play requests missing voice data. The cancel button or leaving the chat prevents a delayed start. | [UI](crates/crangram-ui/tests/media_playback.rs) |
| Request a transcript | Tested | The client handles pending results, rating and exhausted quota. | [UI](crates/crangram-ui/tests/transcribe_translate.rs) · [Client](crates/crangram-client/tests/transfers/transcribe_translate.rs) |
| Record on a real microphone | Device | Record and Resume request microphone access before capture. A blocked prompt opens settings. Recording requires another tap after settings. Revocation pauses capture. A repeated start preserves the paused note. A lock or audio interruption pauses capture. The [voice preview](crates/crangram-client/tests/transfers/voice_recorder.rs) retains its position. The microphone requires an explicit resume. Check permission denial, headset changes and capture after unlock. | [UI](crates/crangram-ui/tests/voice_recorder.rs) |

</details>

### Video and round notes

<details>
<summary>19 checks · C05 M14 M16</summary>

[Files](https://core.telegram.org/api/files) · [Video controls](https://telegram.org/blog/AI-sticker-search-video-improvements) · [Streaming](https://telegram.org/blog/downloads-attachments-streaming)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Seek before a video finishes loading | Tested | The player requests parts from the chosen time. | [Client](crates/crangram-client/tests/transfers/streams.rs) |
| [Copy a video link at the current time](https://telegram.org/blog/ai-sticker-search-video-improvements) | Partial | The player copies a channel or group link with the current second. Forum links preserve the open topic. Protected and temporary messages hide the action. Physical clipboard checks remain open. | [Player](crates/crangram-ui/tests/media_playback.rs) · [Links](crates/crangram-client/tests/deep_links.rs) |
| Open a [timed message link](https://core.telegram.org/api/links#message-links) | Partial | The [launch prompt](crates/crangram-ui/tests/notification_taps.rs) preserves the time. The player waits for the linked post. It accepts seconds, a clock such as `1:23` or a duration such as `1h23m10s`. A [YouTube preview](https://telegram.org/blog/silent-messages-slow-mode#timestamps-and-improved-scrubbing) also accepts timestamps in the message or a direct reply. The [link chooser](crates/crangram-ui/src/presentation/media_player_view_model.rs) offers the [video at that second](crates/crangram-client/src/youtube_preview.rs). Verify handoff after sign-in and playback on a device. | [Navigation](crates/crangram-client/tests/transfers/topic_links.rs) · [Player](crates/crangram-ui/tests/media_playback.rs) |
| Start at a timestamp from a caption | Tested | The first video frame starts at the selected second. | [UI](crates/crangram-ui/tests/media_playback.rs) |
| Recover a stale file reference | Tested | The stream resumes after reference renewal and stops on replacement. | [Client](crates/crangram-client/tests/transfers/streams.rs) |
| Close a stream during a cache write | Tested | The last reader stops new network requests. An explicit download keeps the stream open until it finishes or closes. A late failure cannot affect a reopened player. | [Client](crates/crangram-client/tests/transfers/streams.rs) · [Cranpose regression](https://github.com/samoylenkodmitry/Cranpose/blob/7559aba488bb8abae72b1756369ba2d179e77274/crates/cranpose-services/tests/progressive_media.rs) |
| Replay after clearing cache | Tested | Reopening a cleared stream starts a fresh request. | [Client](crates/crangram-client/tests/transfers/streams.rs) |
| Rotate or toggle captions | Tested | The player dispatches rotation and caption controls. | [UI](crates/crangram-ui/tests/video_controls.rs) |
| Choose [video quality](https://core.telegram.org/api/files) | Partial | The player offers the original and available MP4 resolutions. It hides the selector for single-file videos or when Telegram disables alternatives. Auto uses [Cranpose’s adaptive selector](crates/crangram-client/src/video_quality.rs) with [measured Telegram transfers](crates/crangram-client/src/stream_queue/playback_rate.rs) and playback speed. A manual choice stays fixed until Auto is selected. Retry reopens the failed stream at the current position. A failed alternative also offers the original. Check network changes and decoder recovery on a device. | [UI](crates/crangram-ui/tests/media_playback.rs) · [Client](crates/crangram-client/tests/transfers/streams.rs) |
| Keep the selected file through picture in picture | Partial | The full-screen and floating views share a player. Switching files uses the current playback position. System overlays still need device checks. | [UI](crates/crangram-ui/tests/media_playback.rs) |
| Use picture in picture | Tested | Uses Cranpose's `PlayerDisplayController` (`Use::picture_in_picture()`) for system Picture-in-Picture on desktop and Android with OS-exit synchronization, falling back cleanly to the in-app floating PiP player on hosts without a system controller. | [UI](crates/crangram-ui/tests/cranpose_services.rs) · [Fallback](crates/crangram-ui/tests/video_controls.rs) |
| Double tap the video edges to skip | Tested | The right and left edges skip ten seconds. A double tap resets zoom first. | [UI](crates/crangram-ui/tests/media_playback.rs) |
| Preview frames while scrubbing | Device | A muted decoder follows the slider on the active stream. The video seeks once on release. Phone checks remain open. | [UI](crates/crangram-ui/tests/media_playback.rs) · [Client](crates/crangram-client/tests/transfers/streams.rs) |
| Pinch to scale video | Tested | The video surface handles zoom and reset without starting a second transfer. | [UI](crates/crangram-ui/tests/media_playback.rs) |
| Recover from a network handoff | Device | Check progress and buffered playback after reconnect on a phone. | [Client](crates/crangram-client/tests/transfers/streams.rs) |
| Route playback to a remote screen | Tested | Video and global audio players surface Cranpose's cross-platform `media_route` service (`AirPlay`, `Cast`, `External Display`, `Bluetooth`) with live active route badge, direct handoff, and native route picker launch. | [Cranpose #4071](https://github.com/samoylenkodmitry/Cranpose/pull/4071) · [UI](crates/crangram-ui/tests/parity_wave2.rs) |
| Attach a circular video note | Tested | The client marks the message as round and sends the dimensions. | [UI](crates/crangram-ui/tests/voice_recorder.rs) · [Client](crates/crangram-client/tests/transfers/voice_recorder.rs) |
| Play a round video inline | Partial | The player follows the listener between chats. A draggable video note keeps playback speed and mute state. Controls sit outside the circle. Long scrolls and interruptions still need device checks. | [UI](crates/crangram-ui/tests/media_playback.rs) [Player](crates/crangram-ui/src/media_player/round_video.rs) |
| Record a round video in the chat | Partial | The recorder uses [Cranpose square frames](https://github.com/samoylenkodmitry/Cranpose/pull/4161) and a monotonic clock. It fits a minute in 300 frames, excludes pauses and keeps the note after an encoding error. The picker and recorder preserve the selected thread or quote. A microphone control can mute part or all of the note. Pause opens the [frame controls](crates/crangram-ui/src/round_video_recorder/trim.rs). Adjusting either edge previews that frame. Reset trim restores the full note before recording resumes. The microphone track follows the selected timestamps. A [focus interruption](crates/crangram-ui/tests/camera_capture.rs) pauses the camera and microphone until Resume. The encoder adds an [Opus track](https://opus-codec.org/docs/opus_in_isobmff.html) for microphone audio. Hardware sync and playback in official clients still need checks. | [Client](crates/crangram-client/tests/camera_capture.rs) · [UI](crates/crangram-ui/tests/camera_capture.rs) |

</details>

### Downloads and local storage

<details>
<summary>18 checks · M12 M13 A12 A13</summary>

[Files](https://core.telegram.org/api/files) · [File references](https://core.telegram.org/api/file-references) · [Download queue](https://telegram.org/blog/downloads-attachments-streaming)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Pause and resume a download | Tested | The client continues from the last received part. | [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| Cancel a queued save | Tested | Cancellation invalidates its pending actions. | [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| Retry a failed download | Tested | An error leaves a route to restart the transfer. | [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| Pause or resume a batch | Tested | Later transfers remain outside the selected batch. | [UI](crates/crangram-ui/tests/groups_links_sessions.rs) · [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| Restore pending transfers on restart | Tested | The user must resume. A previous save dialog cannot reopen automatically. | [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| Reject a changed or deleted source | Tested | Restoration drops stale files and protected content. | [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| Prioritize active playback | Tested | Player requests take precedence over background downloads. | [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| Reorder download priority manually | Tested | Lower entries in the Downloads queue support dragging upward or tapping Top (`DownloadAction::MoveToTop`), promoting both queue order and `StreamQueue` part fetch priority ahead of other background downloads while keeping active playback first. | [UI](crates/crangram-ui/tests/downloads_gallery_polls.rs) · [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| See storage usage by chat | Tested | The report separates shared documents and pending downloads. Restored transfers count toward the total before their chats load. It excludes account records. | [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| [Find and remove large cached items](https://telegram.org/blog/hidden-media-zero-storage-profile-pics#zero-storage-usage) | Partial | Storage usage charts local copies by size. Media, Files and Music show identifiable copies in descending size order. Choose files opens one conversation. Select all and Deselect all apply to the visible tab. Review the combined selection before removal. The client rechecks ownership, size and queue state. Older files without a known source stay in the totals. Check the tabs and cleanup under storage pressure on a device. | [Browser](crates/crangram-ui/src/settings_view/storage_usage/browser.rs) · [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| Set the [maximum cache size](https://telegram.org/blog/hidden-media-zero-storage-profile-pics#zero-storage-usage) | Partial | Storage usage accepts a device-wide limit in MiB for streams and downloaded files. The previous 2 GiB default remains. The cache protects queued copies across restarts. Active readers can exceed the limit. The separate image cache still uses retention rules. Check eviction under storage pressure on a device. | [Settings](crates/crangram-ui/src/settings_view/storage_usage/file_limit.rs) · [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| Confirm a full cache clear | Tested | The settings panel allows cancellation before removal. | [UI](crates/crangram-ui/tests/groups_links_sessions.rs) |
| Clear one conversation’s cache | Partial | The original action shipped in v0.1.20. The confirmation belongs to one scan. The client rechecks the account at dispatch. Shared files include media indexed by another account and documents in its download queue. Cleanup checks again before removing files. An unreadable ownership index stops cleanup. The multi-account regression awaits execution. | [PR #129](https://github.com/samoylenkodmitry/crangram/pull/129) |
| Remove old cached files automatically | In v0.1.20 | The app removes expired media at startup and when the retention period changes. It keeps unsent files and separates accounts. | [UI](crates/crangram-ui/tests/passcode_privacy_cache.rs) · [Client](crates/crangram-client/tests/transfers/data_usage.rs) · [Startup](https://github.com/samoylenkodmitry/crangram/blob/v0.1.20/crates/crangram-client/src/client/data_usage.rs#L179) |
| Set storage defaults by [chat type](https://telegram.org/blog/hidden-media-zero-storage-profile-pics) | Partial | Private chats, groups and channels can each inherit the account interval or use a separate interval. Settings shows how many chats need a confirmed type. When Telegram identifies a group or broadcast after startup, CranGram checks the current age and ownership of the affected files again. Streaming cache limits remain separate. | [Client](crates/crangram-client/tests/transfers/data_usage.rs) |
| Change retention for a single chat | Partial | The exception picker searches cloud chats. Each retention choice is a radio button. An exception overrides its category during delayed cleanup too. Use default removes it. Device restart checks remain open. | [Client](crates/crangram-client/tests/transfers/data_usage.rs) [UI](crates/crangram-ui/tests/passcode_privacy_cache.rs) |
| Set automatic downloads by network | Tested | CranGram stores the active profile and pending edits per account. Reconnection resumes queued saves. A rejected save needs an explicit retry. Settings also exposes usage reset. [Photos](crates/crangram-client/tests/transfers/photos.rs) and GIFs use the selected limits. A manual request checks the current photo ID. | [UI](crates/crangram-ui/tests/data_usage.rs) · [Client](crates/crangram-client/tests/transfers/data_usage.rs) |
| Resume after a cold device restart | Device | Verify partial files and new platform file permissions on each target. | [Client](crates/crangram-client/tests/transfers/downloads.rs) |
| Transfer a file near the account limit | Device | Check storage pressure, cancellation and retry with synthetic media. | [Client](crates/crangram-client/tests/transfers/downloads.rs) |

</details>

### Contacts and profiles

<details>
<summary>16 checks · D05–D07</summary>

[Contacts](https://core.telegram.org/api/contacts) · [Profile](https://core.telegram.org/api/profile) · [Colors](https://core.telegram.org/api/colors) · [Profile music](https://telegram.org/blog/profile-music-gift-themes)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Add a contact | Tested | The new chat dialog dispatches creation. | [UI](crates/crangram-ui/tests/contacts_manage.rs) |
| Rename or remove a contact | Tested | The contact flow confirms deletion. | [UI](crates/crangram-ui/tests/contacts_manage.rs) · [Client](crates/crangram-client/tests/transfers/contacts_manage.rs) |
| Import a contact file | Tested | Settings offers opt-in import. [CSV import](crates/crangram-client/src/contacts_manage/csv_import.rs) reads phone columns by heading, including multiple numbers and quoted records. A vCard can use grouped telephone properties. Locking the app or leaving the import screen cancels a pending selection. Verify file access on a device. Reset turns off sync before [Telegram removes numbers without accounts](https://core.telegram.org/method/contacts.resetSaved). Settings offers a [contacts-only export](https://core.telegram.org/api/takeout) for the saved count. Verify account switching and deletion on a device. | [UI](crates/crangram-ui/tests/contacts_manage.rs) |
| [Delete all synced contacts](https://github.com/DrKLO/Telegram/blob/master/TMessagesProj/src/main/java/org/telegram/messenger/ContactsController.java#L460-L467) | Device | Review All Synced Contacts lists the Telegram contacts for this account. Confirmation checks the list against Telegram before turning off sync. CranGram clears saved numbers first. It then [removes the reviewed Telegram contacts](https://core.telegram.org/method/contacts.deleteContacts). Chats and the device address book stay intact. Check partial failure and sync from another device with disposable contacts. | [Review](crates/crangram-ui/src/contacts_manage_ui/removal.rs) · [Client](crates/crangram-client/src/client/contacts_manage/removal.rs) |
| Follow changes in the device address book | Tested | Cranpose’s `rememberDeviceContacts` supplies revisions. The client records [per-account fingerprints](crates/crangram-client/src/client/contacts_manage/receipts.rs) for accepted rows. Edits and Telegram retry requests stay eligible. Check permission changes and duplicate handling across restarts. | [UI](crates/crangram-ui/tests/cranpose_services.rs) · [Client](crates/crangram-client/tests/transfers/contacts_manage.rs) |
| Check and update a username | Tested | The client ignores stale checks and updates the selected handle. | [UI](crates/crangram-ui/tests/profile_media.rs) · [Client](crates/crangram-client/tests/transfers/profile_media.rs) |
| Reorder additional usernames | Tested | The profile handles activation and ordering. | [UI](crates/crangram-ui/tests/profile_media.rs) |
| Browse profile photo history | Tested | The client pages photos and can set an older image as active. | [Client](crates/crangram-client/tests/transfers/profile_media.rs) |
| Upload or remove profile media | Tested | The client covers photo upload, video fallback and deletion. | [Client](crates/crangram-client/tests/transfers/profile_media.rs) |
| Choose who sees a profile image | Partial | Settings loads the [public photo](https://core.telegram.org/constructor/userFull) separately. The picker shows the audience before upload. A [frame selector](crates/crangram-ui/src/settings_view/profile_media/video_cover.rs) sets the static picture for a [profile video](https://telegram.org/blog/profile-videos-people-nearby-and-more). Verify the cover and both audiences from another account. | [UI](crates/crangram-ui/tests/profile_media.rs) [Client](crates/crangram-client/tests/transfers/profile_media.rs) |
| Set a birthday | Tested | The settings flow validates the selected date. | [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Link a personal channel | Tested | The profile editor checks the loaded account before saving. | [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Choose profile music and colors | Tested | The client supports updating personal profile details. | [Client](crates/crangram-client/tests/transfers/extended_profile.rs) |
| Browse groups in common | Tested | The client loads further common-chat pages. | [Client](crates/crangram-client/tests/transfers/extended_profile.rs) |
| Set or reset a contact-specific photo | Tested | The action stays attached to the opened contact. | [UI](crates/crangram-ui/tests/extended_profile.rs) · [Client](crates/crangram-client/tests/transfers/extended_profile.rs) |
| Use profile actions on a narrow screen | Tested | The channel profile keeps its action labels on one line at 320 dp with default and 130% text. The controls have separate touch targets. A tap on Admin Log opens the log for the current channel. | [Tabs](crates/crangram-ui/tests/albums_and_info.rs) · [Actions](crates/crangram-ui/tests/code_block_and_chat_info.rs) |
| Suggest a profile photo to a contact | Tested | Contact profile confirms before uploading a suggestion (`photos.uploadContactProfilePhoto(suggest: true)`), and incoming `messageActionSuggestProfilePhoto` messages render an actionable card accepting via `photos.updateProfilePhoto`. | [Client](crates/crangram-client/tests/transfers/parity_wave2.rs) · [UI](crates/crangram-ui/tests/parity_wave2.rs) |

</details>

### Shared media and files

<details>
<summary>10 checks · D08</summary>

[Search](https://core.telegram.org/api/search) · [Calendar and scrolling](https://telegram.org/blog/shared-media-scrolling-calendar-join-requests-and-more)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Browse photos separately from videos | Tested | Shared tabs use separate server filters. | [Client](crates/crangram-client/tests/transfers/shared_media.rs) |
| Find files, links and audio | Tested | Shared tabs load independent results and offer previous pages. | [UI](crates/crangram-ui/tests/albums_and_info.rs) · [Client](crates/crangram-client/tests/transfers/shared_media.rs) |
| Find voice notes, round videos and GIFs | Tested | A phone can scroll to later media tabs. | [UI](crates/crangram-ui/tests/albums_and_info.rs) |
| Jump to a day in the selected tab | Tested | Clearing the bound restores recent items. | [UI](crates/crangram-ui/tests/albums_and_info.rs) · [Client](crates/crangram-client/tests/transfers/shared_media.rs) |
| Page through overlapping results | Tested | The client removes duplicates and keeps the cursor after failure. | [Client](crates/crangram-client/tests/transfers/shared_media.rs) |
| Play a shared track | Tested | A readable label opens playback from the profile. | [UI](crates/crangram-ui/tests/albums_and_info.rs) |
| Forward a selection from older pages | Tested | Restricted rows stay outside the selection. | [Client](crates/crangram-client/tests/transfers/shared_media.rs) |
| Pinch to change gallery column count | Tested | Shared media gallery tabs render a multi-column grid supporting two-finger/trackpad pinch zoom and density controls (`2`–`5` columns) while preserving the anchored month header. | [UI](crates/crangram-ui/tests/downloads_gallery_polls.rs) |
| Scrub years of shared media by month | Tested | Shared media tabs spanning multiple months display an interactive timeline scrubber with a floating month/year date overlay pill that jumps directly to any month section. | [UI](crates/crangram-ui/tests/downloads_gallery_polls.rs) |
| Open a Markdown file in a formatted reader | Tested | The reader displays downloaded Markdown with formatting and fenced code. Links use Cranpose `UriHandler`. Protected and expiring files hide Copy even if permissions change while the reader is open. | [UI](crates/crangram-ui/tests/power_night_media_markdown.rs) |

</details>

### Contacts and location sharing

<details>
<summary>10 checks · M11</summary>

[Live location](https://core.telegram.org/api/live-location) · [Nearby alerts](https://telegram.org/blog/pinned-messages-locations-playlists)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Share a saved contact | Tested | The attachment picker dispatches the contact card. | [UI](crates/crangram-ui/tests/location_contact.rs) |
| Send a manually entered contact | Tested | The client accepts card details without importing contacts. | [UI](crates/crangram-ui/tests/location_contact.rs) · [Client](crates/crangram-client/tests/transfers/location_contact.rs) |
| Send a fixed location | Tested | The form validates coordinates. | [UI](crates/crangram-ui/tests/location_contact.rs) |
| Update a live location | Tested | New coordinates update the original message. | [UI](crates/crangram-ui/tests/live_location_expiry.rs) |
| Stop or extend a live share | Device | The share card offers timed extensions or sharing until stopped. The [top bar](crates/crangram-ui/src/live_location_bar.rs) lists shares on this device. Stop revokes local updates immediately. The client saves pending stops through reconnects, waits for earlier edits and offers retry when Telegram rejects a stop. Verify expiry and offline stop on two devices. | [Card](crates/crangram-ui/src/media_cards.rs) · [Client](crates/crangram-client/src/client/location_contact.rs) · [Expiry coverage](crates/crangram-ui/tests/live_location_expiry.rs) |
| Pick a location on a map | Tested | The picker renders Web Mercator geographic raster tiles through Cranpose’s shared image loader and HTTP client with attribution, offline graticule fallback, zoom controls, tap/drag pin placement, and venue pins synced with coordinate inputs. | [UI](crates/crangram-ui/tests/location_contact.rs) |
| Search nearby places | Tested | The location picker searches nearby places via Telegram's configured venue bot (`messages.getInlineBotResults` with `geo_point`) and sends `InputMediaVenue` cards. | [UI](crates/crangram-ui/tests/location_contact.rs) · [Client](crates/crangram-client/tests/transfers/location_contact.rs) |
| Keep live position current in the background | Device | CranGram checks the local send receipt and current permission before each automatic edit. It drops fixes from a permission gap and rechecks the message after reconnect. Verify permission loss, offline stops and expiry on phones. | [Tracker](crates/crangram-ui/src/live_location_effects.rs) · [Device receipts](crates/crangram-client/src/client/device_locations.rs) |
| Ignore stale live locations | Tested | Each share rejects earlier GPS fixes and out-of-order updates. Permission recovery skips positions from before access was denied. | [UI](crates/crangram-ui/tests/cranpose_services.rs) |
| Set an arrival or proximity alert | Tested | Live location picker and active location cards support proximity alert radius presets (`100 m`–`5 km`), radius updates, one-tap alert cancellation (`radius = 0`), and automatic hiding on expiry or stop. | [Client](crates/crangram-client/tests/transfers/parity_wave2.rs) · [UI](crates/crangram-ui/tests/parity_wave2.rs) |

</details>

### Forums and topic navigation

<details>
<summary>19 checks · G01 G02</summary>

[Forum](https://core.telegram.org/api/forum) · [Threads](https://core.telegram.org/api/threads) · [Topic layouts](https://telegram.org/blog/direct-to-channel-trim-voice-and-more)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Browse a vertical topic list | Tested | One row per topic displays its latest message. | [UI](crates/crangram-ui/tests/forum_topics.rs) |
| Open the chosen thread | Tested | The header names the selected topic. | [UI](crates/crangram-ui/tests/forum_topics.rs) |
| Return to the list | Tested | Back restores the scroll position in a long forum. | [UI](crates/crangram-ui/tests/forum_topics.rs) |
| Open All messages | Tested | The first row loads the combined history. | [UI](crates/crangram-ui/tests/forum_topics.rs) |
| Open General separately | Tested | General uses a distinct history and a local draft independent of message one. | [UI](crates/crangram-ui/tests/forum_topics.rs) · [Client](crates/crangram-client/tests/drafts.rs) |
| Retry a failed topic load | Tested | The list offers retry and keeps All messages available. | [UI](crates/crangram-ui/tests/forum_topics.rs) |
| Page a long forum | Tested | Visible rows request the next page once. Hidden lists stay idle. | [UI](crates/crangram-ui/tests/forum_topics.rs) |
| Create a topic | Tested | The editor validates the title and offers a color. | [UI](crates/crangram-ui/tests/forum_manage.rs) |
| Rename or change a topic icon | Tested | The client covers topic edits. | [Client](crates/crangram-client/tests/transfers/forum_manage.rs) |
| Pin, reorder or close a topic | Tested | The menu acts on the pressed row. The [composer](crates/crangram-client/src/forum_list/posting.rs) offers another destination when General is hidden or a topic is closed. The [Android client](https://github.com/DrKLO/Telegram/blob/master/TMessagesProj/src/main/java/org/telegram/messenger/ChatObject.java#L2160) recognizes topic owners and topic managers. CranGram checks these rights before sending text and again when an attachment or album finishes uploading. | [UI](crates/crangram-ui/tests/forum_manage.rs) |
| Hide and restore General | Tested | The context menu offers both actions. | [UI](crates/crangram-ui/tests/forum_manage.rs) |
| Confirm topic deletion | Tested | The menu requests an explicit decision. | [UI](crates/crangram-ui/tests/forum_manage.rs) |
| Copy a topic link | Tested | The destination uses the thread root instead of the latest post. | [UI](crates/crangram-ui/tests/forum_topics.rs) · [Client](crates/crangram-client/tests/transfers/topic_links.rs) |
| Search after switching topics | Tested | The old result set cannot replace the new scope. | [Client](crates/crangram-client/tests/transfers/search_filters.rs) · [Client](crates/crangram-client/tests/transfers/search_dates.rs) |
| Schedule inside one topic | Tested | Changing topics clears an obsolete confirmation. | [UI](crates/crangram-ui/tests/forum_topics.rs) |
| Mute one forum topic temporarily | Partial | The topic menu offers presets and [custom mute durations](https://telegram.org/blog/notifications-bots#custom-mute-durations) in minutes, hours or days. The badge keeps fractional hours and distinguishes long mutes from permanent ones. A rejected change preserves the previous deadline. Device delivery still needs verification. | [Menu](crates/crangram-ui/tests/forum_topics.rs) · [Client](crates/crangram-client/tests/transfers/topic_actions.rs) |
| Override topic notification settings | Partial | The [topic menu](crates/crangram-ui/src/forum_topics/alerts.rs) exposes separate radio groups for message previews and sound. It identifies a saved sound even when the tone list is unavailable. A saved tone, silent delivery or the system sound can override the group. Changes preserve timed mutes. Reset restores group settings. Messages and reactions in an unloaded topic share a [settings request](crates/crangram-client/src/client/notifications/topic.rs) before delivery. A failed request suppresses those alerts. A live update supersedes the request. Check notification text, reaction privacy and sound on a device. | [Client](crates/crangram-client/tests/transfers/topic_actions.rs) |
| Choose alternate topic tab layouts | Tested | List opens the vertical topic list. Top and Bottom add scrollable rows for all loaded topics. The gradient blur follows the measured controls at large text sizes. | [Client](crates/crangram-client/tests/transfers/parity_wave3a.rs), [UI](crates/crangram-ui/tests/parity_wave3a.rs) · [Narrow layouts](crates/crangram-ui/tests/forum_topics.rs) |
| Read combined topic updates | Tested | A single service message preserves the new name, reopened state and visibility when they change together. | [Client](crates/crangram-client/tests/media_playback.rs) |

</details>

### Groups and moderation

<details>
<summary>17 checks · G03–G07</summary>

[Channel](https://core.telegram.org/api/channel) · [Rights](https://core.telegram.org/api/rights) · [Member tags](https://core.telegram.org/api/rank) · [Invites](https://core.telegram.org/api/invites) · [Admin log](https://core.telegram.org/api/recent-actions) · [Antispam](https://core.telegram.org/api/antispam)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Create a group or broadcast channel | Tested | The new chat dialog exposes both creation actions. | [UI](crates/crangram-ui/tests/groups_links_sessions.rs) |
| Edit chat identity or public address | Tested | The client handles title and username changes. | [UI](crates/crangram-ui/tests/chat_settings.rs) · [Client](crates/crangram-client/tests/transfers/chat_settings.rs) |
| Upgrade a basic group | Tested | Migration requires two confirmation steps. | [UI](crates/crangram-ui/tests/chat_settings.rs) |
| Control forwarding and saving | Tested | Changing protection updates open messages and discussions. | [Client](crates/crangram-client/tests/transfers/chat_settings.rs) |
| Search, invite and remove members | Tested | The member panel checks permissions and loads more results. | [UI](crates/crangram-ui/tests/member_actions.rs) |
| Edit default permissions and slow mode | Partial | The panel prevents changes before settings load. The [composer](crates/crangram-ui/src/message_view.rs) shows the account’s [next permitted send time](https://core.telegram.org/constructor/channelFull) and keeps Schedule available. A [slow mode rejection](https://core.telegram.org/method/messages.sendMessage) sets a [group deadline](crates/crangram-client/src/client/slow_mode.rs) across topics. CranGram keeps the next draft and enables immediate sending at expiry. Check exemptions and delivery on a device. | [UI](crates/crangram-ui/tests/group_moderation.rs) |
| Edit administrators and custom titles | Tested | The client submits changes to administrator rights and ranks. Active [Telegram Anti-Spam](https://core.telegram.org/api/config#telegram-antispam-user-id) appears once as a read-only administrator. Its row leaves server page offsets unchanged. | [Client](crates/crangram-client/tests/transfers/group_moderation.rs) |
| Respect administrator hierarchy | Tested | The open panel applies new chat rights. Loss of permission cancels pending confirmations. The client blocks changes to owners and protected administrators from the member list. | [UI](crates/crangram-ui/tests/group_moderation.rs) · [Client](crates/crangram-client/tests/transfers/group_moderation.rs) |
| Review restrictions and bans | Tested | The client pages lists and updates restrictions. | [Client](crates/crangram-client/tests/transfers/group_moderation.rs) |
| Give members custom tags | Tested | Supports both administrator member tags and self-assigned group tags (`messages.editChatParticipantRank`) when group default permissions allow editing own rank. | [Client](crates/crangram-client/tests/transfers/parity_wave2.rs) · [UI](crates/crangram-ui/tests/parity_wave2.rs) |
| Transfer group ownership | Tested | Creator confirmation panel with optional 2FA SRP password and "Leave group after transfer" toggle commits `messages.editChatCreator` and leaves on confirmation when chosen. | [Client](crates/crangram-client/tests/transfers/parity_wave2.rs) · [UI](crates/crangram-ui/tests/parity_wave2.rs) |
| Create or revoke an invite | Tested | The UI confirms revocation. The client validates replacements. | [UI](crates/crangram-ui/tests/invite_links.rs) · [Client](crates/crangram-client/tests/transfers/invite_links.rs) |
| Review join requests | Tested | Name search keeps its filter across pages and hides bulk decisions. Each approval link opens its own [request queue](https://core.telegram.org/method/messages.getChatInviteImporters). [Bulk decisions](https://core.telegram.org/method/messages.hideAllChatJoinRequests) show how many requests are loaded and the total across all pages. A fresh page cancels the old confirmation even if the total stays the same. Check live role changes and requests that reach Telegram during submission. | [UI](crates/crangram-ui/tests/invite_links.rs) · [Client](crates/crangram-client/tests/transfers/invite_links.rs) |
| Request another page of invites | Tested | The client checks exact cursors for second pages. | [Client](crates/crangram-client/tests/transfers/invite_links.rs) |
| Scroll through large invite lists | Device | An offline 320-point test reaches applicant 51. The client tests overlapping pages of active links, revoked links and applicants. Physical phone checks remain open. | [UI](crates/crangram-ui/tests/invite_links.rs) |
| Filter recent administrator actions | Tested | The log supports filtering and pagination. | [UI](crates/crangram-ui/tests/admin_log.rs) |
| Configure antispam and challenge mistakes | Partial | The log checks current rights and [Telegram’s group size limit](https://core.telegram.org/api/config#telegram-antispam-group-size-min). Only deletions by the configured [native bot](https://core.telegram.org/method/channels.reportAntiSpamFalsePositive) offer reports. Confirmed reports survive filter changes in the open log. Server enforcement needs a live group. | [UI](crates/crangram-ui/tests/admin_log.rs) · [Client](crates/crangram-client/tests/transfers/admin_log.rs) |

</details>

### Channels and comments

<details>
<summary>22 checks · G08–G12</summary>

[Discussion](https://core.telegram.org/api/discussion) · [Threads](https://core.telegram.org/api/threads) · [Channel inbox](https://core.telegram.org/api/monoforum) · [Suggested posts](https://core.telegram.org/api/suggested-posts) · [Stats](https://core.telegram.org/api/stats) · [Recommend](https://core.telegram.org/api/recommend)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Link a discussion group | Tested | Settings checks the group and asks about history visibility. | [UI](crates/crangram-ui/tests/chat_settings.rs) |
| Distinguish Discuss from post comments | Tested | The header and post footer open different destinations. | [UI](crates/crangram-ui/tests/discussion.rs) |
| Reply inside the selected thread | Tested | A comment keeps the channel draft separate. A failed send retains the excerpt and text. A [matching receipt](crates/crangram-client/tests/transfers/comments.rs) clears only the submitted draft. | [UI](crates/crangram-ui/tests/discussion.rs) |
| Join before commenting | Tested | The thread shows Join when required and hides input in read-only mode. | [UI](crates/crangram-ui/tests/discussion.rs) |
| Return to the original channel post | Tested | Only a post thread offers the original-post action. | [UI](crates/crangram-ui/tests/discussion.rs) · [Client](crates/crangram-client/tests/transfers/comments.rs) |
| Search one comment thread | Tested | Thread results stay separate from the channel query. The [client](crates/crangram-client/tests/transfers/comments.rs) filters deleted comments from late pages and search replies. | [UI](crates/crangram-ui/tests/discussion.rs) |
| Read the comment count on a narrow screen | In v0.1.21 | The header measures the count before it reserves room for the avatar. The full count fits between the actions at 320 dp with 200 comments. | [UI](crates/crangram-ui/tests/discussion.rs) |
| Count new comments during a reply jump | In v0.1.21 | The arrow shows no new arrivals when a quote changes the page or the reader returns. The next incoming comment adds one while the reader is away from the end. | [UI](crates/crangram-ui/tests/discussion.rs) |
| Read older or newer comments | Tested | Retry preserves the original target. The latest button opens the newest page. | [UI](crates/crangram-ui/tests/discussion.rs) |
| Play attachments in a comment | Tested | The thread displays media cards and dispatches playback. | [UI](crates/crangram-ui/tests/discussion.rs) |
| Keep post permissions independent | Tested | Identical comment and channel message numbers cannot share rights. | [UI](crates/crangram-ui/tests/discussion.rs) |
| Open a comment from the [Replies inbox](https://core.telegram.org/api/discussion#replies) | Device | The read-only inbox shows the original author. View in chat checks the inbox copy and opens the corresponding group comment. Verify duplicate alert suppression and a deleted reply with a nonmember account. | [Route](crates/crangram-client/src/client/notifications/inbox.rs) · [UI](crates/crangram-ui/src/message_view.rs) |
| Open a reply alert after restart | Device | A linked-group alert keeps the reply root. A tap checks the forward and comment with Telegram, loads the surrounding page and highlights the comment. Ordinary replies open in the group. Deleting the target clears the highlight and cancels a pending jump. Verify cold starts and read state on phones. | [Client](crates/crangram-client/src/client/notifications/thread.rs) · [UI](crates/crangram-ui/src/comment_thread_view.rs) |
| Mute or unmute a channel | Tested | The chat menu changes the current mute state. | [UI](crates/crangram-ui/tests/chat_menu.rs) |
| Open a channel direct inbox | Tested | Subscribers open their own history and can start a conversation. Administrators can select a subscriber thread. | [Client](crates/crangram-client/tests/transfers/channel_direct_messages.rs) · [UI](crates/crangram-ui/tests/channel_direct_messages.rs) |
| Review a free suggested post | Tested | The inbox exposes review actions. | [UI](crates/crangram-ui/tests/channel_direct_messages.rs) · [Client](crates/crangram-client/tests/transfers/channel_direct_messages.rs) |
| Limit [post review](https://core.telegram.org/api/suggested-posts) to the recipient | Tested | The sender sees the proposal status. The client rejects review attempts for outgoing, missing or decided proposals. A malformed reply leaves the proposal pending. | [UI](crates/crangram-ui/tests/channel_direct_messages.rs) · [Client](crates/crangram-client/tests/transfers/channel_direct_messages.rs) |
| Negotiate a paid suggested post | Eligibility | Check price, currency, schedule and refund conditions separately. | — |
| View channel and post statistics | Tested | The panel requests graphs and individual post statistics. | [UI](crates/crangram-ui/tests/chat_stats.rs) |
| Inspect public forwards and group activity | Tested | The stats panel shows forwards and activity rankings. | [UI](crates/crangram-ui/tests/chat_stats.rs) |
| Find similar channels | Tested | The related list supports joining and opening a result. | [UI](crates/crangram-ui/tests/community_discovery.rs) |
| Browse a personalized channel feed | Tested | Channel Feed wires `feed.*` tabs, density, interest categories, post feedback, hidden channels and graceful local fallback when server feed endpoints are unavailable. | [Client](crates/crangram-client/tests/transfers/parity_wave3b.rs) · [UI](crates/crangram-ui/tests/parity_wave3b.rs) |

</details>

### Communities and group messages

<details>
<summary>7 checks · G11 G12 B07</summary>

[Communities](https://telegram.org/blog/communities-editor-invisible-messages) · [Welcome messages](https://telegram.org/blog/welcome-messages-buttons-TG-13)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Open a linked community | Tested | The chat profile loads linked community details. | [UI](crates/crangram-ui/tests/community_discovery.rs) |
| Change community membership | Tested | The community view dispatches membership and navigation actions. | [UI](crates/crangram-ui/tests/community_discovery.rs) · [Client](crates/crangram-client/tests/transfers/community_discovery.rs) |
| Collapse a joined community | Tested | The joined list allows collapsing entries. | [UI](crates/crangram-ui/tests/community_discovery.rs) |
| Manage a group welcome message | Tested | The client covers the welcome message lifecycle. | [Client](crates/crangram-client/tests/transfers/group_ephemeral.rs) |
| Use a temporary group post | Tested | The panel handles interactive buttons and deletion. | [UI](crates/crangram-ui/tests/group_ephemeral.rs) |
| See a private bot response inside a group | Tested | Filters temporary ephemeral bot responses to the intended recipient with an inline Only visible to you banner, expiry countdown, automatic expiry removal, and Dismiss. | [Client](crates/crangram-client/tests/transfers/parity_wave3a.rs), [UI](crates/crangram-ui/tests/parity_wave3a.rs) |
| Confirm an interactive button destination | Tested | Interactive external URL, copy-text, and protected bot callback buttons prompt with their exact destination or payload before opening, copying, or executing. | [UI](crates/crangram-ui/tests/parity_wave3a.rs) |

</details>

### Calls and live broadcasts

<details>
<summary>30 checks · C01–C03 C05</summary>

[Calls](https://core.telegram.org/api/calls) · [Group calls](https://core.telegram.org/api/group-calls) · [Group call verification](https://core.telegram.org/api/end-to-end/group-calls) · [Conference links](https://telegram.org/blog/group-calls-made-easy)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Answer a ringing call | Tested | The in-call controls replace the ringing controls. | [UI](crates/crangram-ui/tests/call_ringing.rs) |
| Keep a pending call minimized | Tested | Server acknowledgement preserves the minimized state. | [UI](crates/crangram-ui/tests/call_ringing.rs) |
| Connect two live voice peers | Device | Verify microphone, speaker route and mutual verification display. | [UI](crates/crangram-ui/tests/call_history.rs) |
| Make a one-to-one video call | Device | The client negotiates incoming H.264, VP8 and VP9 according to decoder support. [VP8 reassembly](crates/crangram-voip/src/tgcalls/vp8.rs) handles the [RTP payload descriptor](https://www.rfc-editor.org/rfc/rfc7741.html#section-4.2). Verify remote frames, camera flip and reconnect on physical devices. | [UI](crates/crangram-ui/tests/call_ringing.rs) |
| Filter missed calls and redial | Tested | The call list filters history and dispatches redial. | [UI](crates/crangram-ui/tests/call_history.rs) |
| Switch audio routes during a call | Tested | The client issues route and network handoff requests. | [UI](crates/crangram-ui/tests/call_history.rs) · [Client](crates/crangram-client/tests/transfers/call_history.rs) |
| Switch to Bluetooth or a wired headset | Device | The [output picker](crates/crangram-ui/src/media_route_controls.rs) lists routes from Cranpose during calls and broadcasts. Calls pause voice recording and stop broadcast playback. Check routing and unplug behavior on hardware. | [UI](crates/crangram-ui/tests/call_history.rs) |
| Submit a call rating | Tested | The post-call dialog dispatches feedback. | [UI](crates/crangram-ui/tests/call_history.rs) |
| Use the native incoming call screen | Tested | Reports incoming, outgoing, connected, muted, and ended 1:1 VoIP calls through Cranpose's `call_ui` service (`Use::call_ui()`, Apple CallKit `CXProvider`, Android Telecom `ConnectionService` + `CallStyle`) and dispatches OS answer/decline/end/mute/hold events via `rememberCallUiEvents`. Hold preserves an earlier mute. Mute releases the input. A failed input opens the call muted. Unmute requests access for that call. The new regressions await execution and a device check. | [Client](crates/crangram-client/tests/transfers/voip_screen_share.rs) · [UI](crates/crangram-ui/tests/cranpose_services.rs) |
| Share a screen in a private call | Partial | A connected call offers confirmation on supported devices. CranGram waits for a new frame before it signals a screen stream. The [capture subscription](crates/crangram-client/src/client/screen_stream.rs) ends on hold, interruption, lock or hangup. Verify the permission prompt and remote picture on devices. | [Client](crates/crangram-client/tests/transfers/voip_screen_share.rs) · [UI](crates/crangram-ui/tests/cranpose_services.rs) |
| Start a conference from a standalone link | Partial | CranGram creates and opens `t.me/call/<slug>` links. The [join action](crates/crangram-ui/src/group_call_dialog/conference.rs) offers text only or [encrypted audio](crates/crangram-client/src/client/room_audio.rs) with the microphone off. Unmute requests microphone permission for the current visit. A grant after leaving cannot unmute the next visit. The microphone and [camera](crates/crangram-client/src/client/room_audio/camera.rs) start off. A verified visit can publish [encrypted H.264](crates/crangram-voip/src/tgcalls/group_video.rs) when the server offers compatible video. The client requires a local action and server confirmation. The client can [resend missing camera packets](crates/crangram-voip/src/tgcalls/group_rtx.rs) when Telegram negotiates retransmission. A participant can [watch a camera or screen](crates/crangram-ui/src/group_call_dialog/receiver.rs) through the [encrypted receiver](crates/crangram-voip/src/tgcalls/group_receiver.rs). It accepts H.264 and [VP8](crates/crangram-voip/src/tgcalls/vp8.rs) on supported [Cranpose decoders](https://github.com/samoylenkodmitry/Cranpose/pull/4148). A viewer can select cameras and shared screens together. Verify simultaneous decoding, codec switches and recovery from lost packets on devices. | [UI](crates/crangram-ui/tests/group_calls.rs) · [Client](crates/crangram-client/tests/transfers/group_calls.rs) |
| Compare conference verification symbols | Partial | The client checks the signed membership. The [coroflow refresh](crates/crangram-ui/src/data/conference_refresh.rs) runs only while joined. [Telegram requires](https://core.telegram.org/api/end-to-end/group-calls#subchains) a one-second interval during verification and five seconds otherwise. The call shows the response count for each verification phase. A temporary refresh error shows a notice until the affected chain catches up. Check recovery with another client. Tap the [four symbols](crates/crangram-ui/src/call_verification.rs) to enlarge them. The card announces the order and returns to its compact size when the symbols change. [Recovery](crates/crangram-client/src/client/conference.rs) preserves the text or audio choice after a membership error, including a rejected microphone or camera change. Compare the four symbols after rejoining. Check that both inputs stay off until you enable them. | [Protocol](crates/crangram-voip/src/conference/verification.rs) · [Refresh](crates/crangram-ui/src/data/conference_refresh.rs) |
| Send encrypted text and reactions during a conference | Partial | The composer offers [Telegram’s in-call styles](https://core.telegram.org/api/end-to-end/group-calls#conference-in-call-messages) for bold, italic, underline, strikethrough and spoilers. Code and link markup remain plain text. The [picker](crates/crangram-ui/src/group_call_dialog/conference/reactions.rs) offers Telegram’s active emoji and resolved recent custom emoji. A reaction animates on arrival. Custom art uses local media. Reaction confirmations leave the draft intact. A text receipt clears only the submitted revision, even if the user typed identical text again. Automatic membership recovery keeps unsent text in the open panel. A fresh join starts with an empty editor. Live checks with an official client and Telegram’s full effect assets remain open. | [Messages](crates/crangram-client/src/client/conference/messages.rs) · [Panel](crates/crangram-ui/src/group_call_dialog/conference.rs) |
| Schedule a group call | Tested | The client covers scheduled rooms, invitations and participants. | [Client](crates/crangram-client/tests/transfers/group_calls.rs) |
| Raise a hand or moderate speakers | Tested | The room dispatches hand, mute and moderation actions. | [UI](crates/crangram-ui/tests/group_calls.rs) |
| Hear and see multiple participants | Partial | [Two speakers](crates/crangram-client/src/client/broadcast/participant.rs) follows two distinct publishers. [Grid](crates/crangram-ui/src/group_call_dialog/broadcast_player.rs) lets viewers select individual publishers. Their screens or cameras follow the room audio clock. Viewers can choose [low, medium or high video quality](https://core.telegram.org/api/group-calls) for separate streams. The client keeps the current video until its replacement arrives. Combined RTMP stays at full quality. Quality switching has source checks only. The [WebRTC transport](crates/crangram-voip/src/tgcalls/group_transport.rs) connects group voice over UDP. The [mixer](crates/crangram-voip/src/tgcalls/group_voice.rs) separates speakers by source. The [participant lookup](crates/crangram-client/src/client/room_audio/sources.rs) resolves speakers beyond the current page without advancing the list. The [encrypted conference viewer](crates/crangram-client/src/client/room_audio/viewer.rs) keeps selected cameras in a [grid](crates/crangram-ui/src/group_call_dialog/receiver.rs). Shared screens keep the full panel width. Select a feed again to stop it or use Stop watching to close all feeds. Live checks remain for multiple publishers and decoder limits. | [Client](crates/crangram-client/tests/transfers/group_calls.rs) |
| Share or record a group session | Partial | Hosts can name a [recording](https://core.telegram.org/method/phone.toggleGroupCallRecord) and choose audio only or video with portrait or landscape orientation. The badge uses Telegram’s start time. A confirmed stop offers Saved Messages. A [screen presentation](crates/crangram-client/src/client/room_audio/screen_share.rs) requires consent and a separate H.264 connection. WebRTC rooms and conferences support it. RTMP viewers cannot present. Verify recording delivery, OS permissions and screen reception with another client. | [UI](crates/crangram-ui/tests/group_calls.rs) |
| Find the [broadcast data center](https://core.telegram.org/api/group-calls) | Tested | The room uses the stream address from Telegram. The offline test observes the connection to a different data center. A missing route prevents a request to the home connection. | [Client](crates/crangram-client/tests/transfers/group_calls.rs) |
| Refresh a broadcast after it starts | Tested | Refresh asks for new room details if the stream has no route yet. A late error from a previous visit leaves the current request intact. | [Client](crates/crangram-client/tests/transfers/group_calls.rs) |
| Select a replay position | Tested | The viewer shows the time behind live. Back and Forward move from the selected position. Go live clears the selection. These tests cover the controls and room state. | [UI](crates/crangram-ui/tests/group_calls.rs) · [Client](crates/crangram-client/tests/transfers/group_calls.rs) |
| Refresh a room with large text | Tested | The recording label and Refresh wrap onto separate lines at 320 points with 130% text. The room hides the reload action during playback so a refresh cannot discard the stream. | [UI](crates/crangram-ui/tests/group_calls.rs) |
| Start and stop watching a broadcast | Tested | A joined viewer can start video in a room with a stream address. Stop applies to that visit. The UI test checks the commands. | [UI](crates/crangram-ui/tests/group_calls.rs) |
| Load the next [combined audio and video segment](https://core.telegram.org/api/group-calls) | Tested | The client reads the stream header and queues one part ahead. A seek discards the old queue. The test checks the requested timestamps and the exact MP4 bytes. | [Client](crates/crangram-client/tests/transfers/group_calls.rs) |
| Retry a segment before publication | Tested | The view model retries the same timestamp after the stream delay. A stopped player ignores the old retry. | [UI](crates/crangram-ui/tests/group_calls.rs) · [Client](crates/crangram-client/tests/transfers/group_calls.rs) |
| Move live video into picture-in-picture | Device | Supported hosts expose a system window button. The player keeps the same playback session and hides the room sheet controls. Verify window transitions and rotation on hardware. | [Player](crates/crangram-ui/src/group_call_dialog/broadcast_player.rs) |
| Read live captions | Device | The player offers captions when the combined stream carries a selectable text track. Cranpose supplies the timed text. Separate publisher tracks still need checks. | [Player](crates/crangram-ui/src/group_call_dialog/broadcast_player.rs) |
| Join a live broadcast or replay | Partial | The [story viewer](crates/crangram-client/src/client/group_calls/listener.rs) opens the stream in [live story media](https://core.telegram.org/api/group-calls#live-stories). The tray identifies active broadcasts. The viewer joins as a listener after a separate tap. A regular call in the same channel keeps its own identity. Device playback and story transitions need live checks. The [player](crates/crangram-ui/src/group_call_dialog/broadcast_player.rs) offers automatic video, audio only, two speakers or a specific camera or screen. The viewer can pause or retry playback. The [client](crates/crangram-client/src/client/broadcast/participant.rs) matches video to each audio segment. Go live requests a fresh [broadcast timestamp](https://core.telegram.org/api/group-calls#rtmp-mode). Pause survives a seek or a change of media server. The player offers picture in picture for grids with video. These paths have source checks only. Live joins, source changes, recovery and sync still need device checks. | [Client](crates/crangram-client/tests/transfers/group_calls.rs) |
| Comment during a live stream | Tested | The overlay sends free comments and displays paid highlights. Public calls and live stories use [Telegram’s character limit and display time](https://core.telegram.org/api/config#group-call-message-length-limit) when available. Delayed comments expire from the original message time. [Authors can delete their own comments](https://core.telegram.org/method/phone.deleteGroupCallMessages). Administrators and live story hosts can review a single comment or [all comments by its author](https://core.telegram.org/method/phone.deleteGroupCallParticipantMessages). Spam reporting requires a separate choice. The client checks the room again and keeps the draft until Telegram confirms delivery. A new edit survives a late receipt. These changes have source checks only. | [Client](crates/crangram-client/tests/transfers/parity_wave3b.rs) · [UI](crates/crangram-ui/tests/parity_wave3b.rs) |
| Stream from an external broadcasting app | Tested | The [host panel](crates/crangram-client/src/client/group_call_stream/rtmp.rs) masks keys by default. Hosts can copy without revealing or confirm key replacement. Locking the app, leaving the panel or losing host rights invalidates access. Live encoder checks remain open. | [Client](crates/crangram-client/tests/transfers/parity_wave3b.rs) · [UI](crates/crangram-ui/tests/parity_wave3b.rs) |
| Read group call history in chat | Tested | A service message identifies voice and video calls. Ended calls can show a duration. | [Client](crates/crangram-client/tests/media_playback.rs) |

</details>

### Bots and Mini Apps

<details>
<summary>16 checks · B01–B03</summary>

[Commands](https://core.telegram.org/api/bots/commands) · [Buttons](https://core.telegram.org/api/bots/buttons) · [Inline](https://core.telegram.org/api/bots/inline) · [Webapps](https://core.telegram.org/api/bots/webapps) · [Mini Apps](https://core.telegram.org/bots/webapps) · [Games](https://core.telegram.org/api/bots/games) · [Login links](https://core.telegram.org/api/url-authorization)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Start a bot with a parameter | Tested | The bot screen dispatches the start command. | [UI](crates/crangram-ui/tests/bot_interactions.rs) · [Client](crates/crangram-client/tests/transfers/bot_interactions.rs) |
| Discover commands and open the bot menu | Tested | The UI exposes commands and menu actions. | [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Answer a reply keyboard | Tested | The pressed button dispatches a reply. | [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Handle an inline callback | Tested | The alert dialog displays a bot response and dismisses it. | [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Search an inline bot | Tested | The client pages results and can switch to private chat. | [Client](crates/crangram-client/tests/transfers/bot_interactions.rs) |
| Send an inline result | Tested | The result action preserves the selected bot result. | [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Review a bot website login | Tested | The dialog asks for confirmation before authorizing a URL. | [UI](crates/crangram-ui/tests/bot_extensions.rs) |
| Share a requested peer | Tested | The picker dispatches the selected peer. | [UI](crates/crangram-ui/tests/bot_extensions.rs) · [Client](crates/crangram-client/tests/transfers/bot_extensions.rs) |
| Open a game and share a score | Tested | The game panel handles leaderboard updates and score sharing. | [UI](crates/crangram-ui/tests/bot_extensions.rs) |
| Manage attachment menu bots | Tested | Settings toggles bots and opens the selected app. | [UI](crates/crangram-ui/tests/mini_apps.rs) |
| Confirm a Mini App permission | Tested | The UI covers permission prompts and closing confirmation. | [UI](crates/crangram-ui/tests/mini_apps.rs) |
| Reject unsupported Mini App targets | Tested | The client rejects insecure URLs and unsupported wallet requests. | [Client](crates/crangram-client/tests/transfers/mini_apps.rs) |
| Run a Mini App inside Telegram | Partial | The WebView exchanges button events, theme colors and viewport size with the page. Close confirmation hides the view. Device checks remain for navigation and permissions. | [UI](crates/crangram-ui/tests/desktop_host_and_webview.rs) · [#151](https://github.com/samoylenkodmitry/crangram/pull/151) |
| Keep multiple Mini Apps available | Tested | Active Mini Apps can be minimized to a floating dock tray, preserved when opening another Mini App, reopened without losing URL/query state, and dismissed individually. | [Client](crates/crangram-client/tests/transfers/parity_wave2.rs) · [UI](crates/crangram-ui/tests/parity_wave2.rs) |
| Use attachment or device features in a Mini App | Tested | Independent per-bot File Attachments (`rememberOpenFileLauncher`), Location (`cranpose_services::location::rememberLocation`), and Motion Sensors (`cranpose_services::device_motion::rememberDeviceMotion`) permission grants and immediate revocation in `mini_app_device_ui.rs` + `mini_apps.rs`. | [Client](crates/crangram-client/tests/transfers/parity_wave3c.rs) · [UI](crates/crangram-ui/tests/parity_wave3c.rs) |
| Add a Mini App to the home screen | Tested | Active Mini Apps display verified bot/host identity and pin home-screen or desktop shortcuts via Cranpose's `home_shortcut` service (plus `web_app_add_to_home_screen` / `web_app_check_home_screen` bridge events and unsupported fallback guidance). | [Cranpose #4070](https://github.com/samoylenkodmitry/Cranpose/pull/4070) · [UI](crates/crangram-ui/tests/parity_wave2.rs) |

</details>

### Stories and highlights

<details>
<summary>16 checks · B04 B05 G13</summary>

[Stories](https://core.telegram.org/api/stories) · [Boost](https://core.telegram.org/api/boost) · [Story albums](https://telegram.org/blog/post-search-story-albums-and-more) · [Live stories](https://telegram.org/blog/live-stories-gift-auctions)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Open a story from a notification or link | Device | The preview checks the requested story. The client uses Telegram’s self peer when the author opens a reaction alert on their own story. View Story opens the matching item. The viewer sends a read receipt for an active story after that tap. A pinned link can open an expired photo without marking new stories as read. | [Preview](crates/crangram-client/src/client/deep_link_preview.rs) · [Sheet](crates/crangram-ui/src/deep_link_sheet.rs) |
| Open a story from the tray | Tested | The chat list requests the first page when connected. More stories loads the next page. Retry stories repeats a failed load. The tray marks an incoming [live story](https://core.telegram.org/api/group-calls#live-stories) with a LIVE badge. A tap opens its card even when an earlier photo is unread. Joining the broadcast takes a second tap. A [tray refresh](crates/crangram-client/src/client/stories/tray.rs) keeps the selected story by ID. The tray drops expired entries even on a delayed page. A call ending removes its badge. Check the expiry deadline on a device. | [UI](crates/crangram-ui/tests/stories.rs) · [Client](crates/crangram-client/tests/transfers/stories.rs) |
| Reply or react to a story | Tested | The viewer dispatches replies and reactions. It now offers eligible standard emoji from the account catalog. [Updates](crates/crangram-client/src/client/stories/reactions.rs) sync a replacement or removal across the tray and collections. The new picker and cross-device behavior still need verification. | [UI](crates/crangram-ui/tests/stories.rs) |
| Mute or report a story | Tested | The viewer exposes separate actions. | [UI](crates/crangram-ui/tests/stories.rs) |
| Publish a story from a file | Tested | The composer submits an audience and expiry selection. | [UI](crates/crangram-ui/tests/stories.rs) |
| Edit an existing story | Tested | The client covers edit and deletion. | [Client](crates/crangram-client/tests/transfers/stories.rs) |
| Archive or pin a story | Tested | The client records changes to profile visibility. | [Client](crates/crangram-client/tests/transfers/stories.rs) |
| Organize highlights | Tested | View opens a saved story preview from the [archive or highlights](https://core.telegram.org/api/stories#story-archive). Expiry preserves saved entries. Delete removes them. The new regression has not run. | [UI](crates/crangram-ui/tests/stories.rs) |
| Page through story viewers | Tested | The client loads additional viewer pages. | [Client](crates/crangram-client/tests/transfers/stories.rs) |
| Post a channel story | Tested | The composer shows boost quota and dispatches publication. | [UI](crates/crangram-ui/tests/channel_stories.rs) · [Client](crates/crangram-client/tests/transfers/channel_stories.rs) |
| Check a channel boost level | Partial | Channel stories show the current level. The profile now offers boost assignment. Confirm the updated level on a live channel. | [Client](crates/crangram-client/tests/transfers/channel_stories.rs) |
| Capture live or dual-camera stories | Tested | `StoryComposerDialog` provides Live Camera and Dual Camera (front + back PiP with corner cycle and lens swap) modes backed by Cranpose's `camera` service, staging composited PNG photos or H.264 MP4 story videos before publishing. | [Client](crates/crangram-client/tests/camera_capture.rs) · [UI](crates/crangram-ui/tests/camera_capture.rs) |
| Edit story overlays | Tested | Composer and editor support movable caption coordinates, URL links (`mediaAreaUrl`), music overlays and reaction stickers (`mediaAreaSuggestedReaction`) with viewer badges. | [Client](crates/crangram-client/tests/transfers/parity_wave3b.rs) · [UI](crates/crangram-ui/tests/parity_wave3b.rs) |
| Repost an eligible story or channel message | Tested | Reposts carry story (`fwd_from_id`/`fwd_from_story`) and channel post (`inputMediaAreaChannelPost`) attribution with audience rules while blocking protected (`noforwards`) sources. | [Client](crates/crangram-client/tests/transfers/parity_wave3b.rs) · [UI](crates/crangram-ui/tests/parity_wave3b.rs) |
| Broadcast a live story | Tested | The owner selects an audience. The [story author picker](https://core.telegram.org/method/channels.getSendAs) saves a separate comment identity per stream. A rejected change keeps the previous author. Comments and end actions use the [story’s own video stream](https://core.telegram.org/api/group-calls#live-stories). The dialog waits for Telegram to confirm a recording or deletion. Live publishing and playback still need a device check. | [Client](crates/crangram-client/tests/transfers/parity_wave3b.rs) · [UI](crates/crangram-ui/tests/parity_wave3b.rs) |
| Use stealth viewing or extended viewer history | Eligibility | Check the account entitlement before offering these actions. | — |

</details>

### Notifications and background delivery

<details>
<summary>16 checks · C09–C11 A11</summary>

[Push updates](https://core.telegram.org/api/push-updates) · [Ringtones](https://core.telegram.org/api/ringtones) · [Notification sounds](https://telegram.org/blog/notifications-bots)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Set defaults by conversation type | Tested | CranGram now requests private chat, group and channel defaults at sign-in. The client queues IDs while the initial request is pending. A read or deletion can remove a queued alert before delivery. The new startup path needs verification. | [UI](crates/crangram-ui/tests/notify_settings.rs) · [Client](crates/crangram-client/tests/transfers/notify_settings.rs) |
| Set a timed mute | Tested | Per-chat preferences override the category default. The [custom editor](crates/crangram-ui/src/dialog_snooze/custom.rs) supports both scopes. Category timers now refresh inherited chat icons and unread counts at expiry. Custom delivery needs a device check. | [UI](crates/crangram-ui/tests/notify_settings.rs) · [Client](crates/crangram-client/tests/transfers/notify_settings.rs) |
| Hide notification text | Tested | The delivery path applies preview redaction. The client now hides message text if Telegram returns no preview policy. | [Client](crates/crangram-client/tests/transfers/notify_settings.rs) |
| Manage exceptions and reset settings | Tested | The open editor inherits defaults after a reset. A later edit sends only the changed fields. Live settings supersede older acknowledgments. These paths need device checks. | [UI](crates/crangram-ui/tests/notify_settings.rs) · [Client](crates/crangram-client/tests/transfers/notify_settings.rs) |
| Assign and remove a saved ringtone | Tested | The client covers selection, removal and live updates. | [Client](crates/crangram-client/tests/transfers/ringtones_and_actions.rs) |
| Install a Telegram notification sound | Device | Settings shows [Telegram’s limits](https://core.telegram.org/api/ringtones) and local installation status. Upload requests a save. Selecting a saved sound starts installation. Install and Retry use the account’s current file reference. [Cranpose #4129](https://github.com/samoylenkodmitry/Cranpose/pull/4129) with [#4131](https://github.com/samoylenkodmitry/Cranpose/pull/4131) supports clips on Android, iOS, Linux and macOS. Check playback after restart, remote deletion and sign-out. [Windows toast audio](https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/app-notifications-custom-audio) uses local app data when Windows exposes that storage. The portable ZIP still needs a playback check. | [Transfer](crates/crangram-client/src/client/ringtone_files.rs) · [Device queue](crates/crangram-ui/src/data/notification_clips.rs) |
| Request notification permission | Tested | The UI waits for explicit input. [Cranpose #4176](https://github.com/samoylenkodmitry/Cranpose/pull/4176) lets users open notification settings on Android and iOS when access is off. Only the platform answer enables delivery. The return from system settings still needs a device check. | [UI](crates/crangram-ui/tests/notification_taps.rs) |
| Open an alert for another account | Tested | The route waits for sign-in and checks account identity. | [UI](crates/crangram-ui/tests/notification_taps.rs) · [UI](crates/crangram-ui/tests/multi_account.rs) |
| Route a cold tap into a forum | Tested | The client distinguishes General and archived forum destinations. | [Client](crates/crangram-client/tests/transfers/notifications.rs) |
| Reply, mark read or mute from an alert | Tested | Existing client tests cover the lock guard. The new [alert index](crates/crangram-client/src/client/posted_alerts.rs) tracks alerts during the current session so reads and deletions can dismiss them. This change still needs verification. | [Client](crates/crangram-client/tests/transfers/ringtones_and_actions.rs) |
| Keep a locked conversation unread | Tested | The notification omits the sender and message. | [Client](crates/crangram-client/tests/transfers/notifications.rs) |
| Deliver alerts after force quit | Device | The mobile hosts still need [APNs and FCM setup](https://core.telegram.org/api/push-updates). Verify a wakeup with the app process absent. | [Audit](https://github.com/samoylenkodmitry/crangram/pull/131) |
| Refresh tokens after permission changes | Device | [Registration](crates/crangram-client/src/client/push.rs) follows [Cranpose token events](https://github.com/samoylenkodmitry/Cranpose/pull/4169) without waiting for a message. The client checks the account list after each reply. Revocation withdraws tracked alerts and requests [removal](https://core.telegram.org/method/account.unregisterDevice) of confirmed tokens for the active account. [Rotation and revocation](crates/crangram-client/tests/transfers/push_registration.rs) need device checks. | [UI](crates/crangram-ui/tests/notification_taps.rs) |
| Use native notification buttons | Partial | [Cranpose #4123](https://github.com/samoylenkodmitry/Cranpose/pull/4123) supplies Android and iOS actions. [Cranpose #4134](https://github.com/samoylenkodmitry/Cranpose/pull/4134) adds Linux buttons and replies on desktops that advertise `inline-reply`. [Cranpose #4136](https://github.com/samoylenkodmitry/Cranpose/pull/4136) supports macOS app bundles. [Cranpose #4137](https://github.com/samoylenkodmitry/Cranpose/pull/4137) adds Windows actions while the app runs. [Cranpose #4139](https://github.com/samoylenkodmitry/Cranpose/pull/4139) fixes the macOS exports and Windows storage binding. [Cranpose #4151](https://github.com/samoylenkodmitry/Cranpose/pull/4151) registers per-user activation for unpackaged Windows apps. The live handler and the launch handler share a one-use reference. Check replies after exit and local sound support in the portable ZIP. [CranGram](crates/crangram-client/src/notification_controls.rs) offers Mark read and Mute for 1 hour. Writable conversations offer Reply when the app lock is disabled. The client retains a native action during connection and dialog loading. A deleted message or discussion root cancels a queued reply and its lookup. CranGram withdraws the affected alerts. CranGram also checks the channel history cutoff before it handles a late tap or action. An action for another signed-in account asks before switching. The prompt names the destination account and keeps reply text private. The client checks both account identities again before it switches. A topic mute first [loads current settings](https://core.telegram.org/method/account.getNotifySettings) for the [specific topic](https://core.telegram.org/constructor/inputNotifyForumTopic). The [client](crates/crangram-client/src/client/topic_actions.rs) preserves preview privacy and sound. CranGram waits for Telegram to confirm a cloud read, mute or inline reply before it requests dismissal. A pending reply keeps its notification identity across restart. A repeated tap cannot submit it twice while the receipt is missing. A rejected read keeps the unread count. A rejected mute keeps the previous deadline. A [read receipt](crates/crangram-client/src/client/notifications/read.rs) applies to the original account and message range. Topic and discussion receipts leave other threads alone. The [regressions](crates/crangram-client/tests/transfers/ringtones_and_actions.rs) have source checks only. Verify delivery and cold starts on each OS. | [Client](crates/crangram-client/src/client/notifications.rs) |
| Receive story alerts | Device | Live updates apply the [story mute and sender settings](https://core.telegram.org/constructor/peerNotifySettings). A read, expiry or deletion dismisses the matching alert. Pending settings cannot release an expired alert. Check background delivery and account switching. | [Updates](crates/crangram-client/src/client/stories/live.rs) · [Routing](crates/crangram-client/src/client/notifications.rs) |
| Choose reaction alerts by sender | Partial | Settings supports [sender and preview choices](https://core.telegram.org/constructor/reactionsNotifySettings). The [client](crates/crangram-client/src/client/reaction_alerts.rs) defers unread reactions on cached outgoing messages while notification preferences load. Read receipts or removal cancel pending alerts. A deleted discussion root withdraws its reaction alerts and cancels pending ones. New reactions cannot reopen a thread below the channel history cutoff. A [story reaction](crates/crangram-client/src/client/stories/reactions.rs) links to the author’s story. Pending story reactions use the confirmed preview setting. Silent alerts request visible delivery without sound. Installed Telegram tones use the same device clip as message and story alerts. Verify delivery and filtering on a device. | [Client](crates/crangram-client/tests/transfers/parity_wave2.rs) · [UI](crates/crangram-ui/tests/parity_wave2.rs) |

</details>

### Reading and languages

<details>
<summary>12 checks · B09 B10 C06 X01</summary>

[Translation](https://core.telegram.org/api/translation) · [Transcribe](https://core.telegram.org/api/transcribe) · [Fact checks](https://core.telegram.org/api/factcheck) · [Instant View](https://instantview.telegram.org/) · [Browser choice](https://telegram.org/blog/watch-apps-and-more)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Read a cached Instant View article | Tested | The reader supports anchors, details and related content. | [UI](crates/crangram-ui/tests/instant_view.rs) |
| Recover from an article error | Tested | The error screen offers a browser fallback and Back. | [UI](crates/crangram-ui/tests/instant_view.rs) |
| Display a fact check | Tested | The note stays below the original message. | [UI](crates/crangram-ui/tests/fact_check.rs) |
| Retry an incomplete fact check | Tested | The original message stays readable during refresh. | [UI](crates/crangram-ui/tests/fact_check.rs) |
| Translate text or a caption | Tested | The client ignores stale responses after edits. | [Client](crates/crangram-client/tests/transfers/transcribe_translate.rs) |
| Choose a translation language | Tested | The settings form saves the target and excluded languages. | [UI](crates/crangram-ui/tests/transcribe_translate.rs) |
| Translate an entire conversation automatically | Tested | The live translation bar batch-translates cloud messages, auto-translates live arrivals, and respects per-chat disable. | [Client](crates/crangram-client/tests/transfers/transcribe_translate.rs) · [UI](crates/crangram-ui/tests/chat_translate_and_incoming_share.rs) |
| Change interface language and time format | Tested | The UI updates clock format and layout direction. | [UI](crates/crangram-ui/tests/localization.rs) |
| Use language-specific plural forms | Tested | Russian plural tests cover the displayed forms. | [UI](crates/crangram-ui/tests/localization.rs) |
| Read mixed right-to-left and left-to-right text | Device | Verify handles, punctuation, selection and screen-reader order. | [UI](crates/crangram-ui/tests/localization.rs) |
| Choose a browser per link | Tested | Per-link browser chooser powered by Cranpose `UriHandler::available_browsers` / `open_uri_in_browser` (`#4072`) with Instant View Reader handoff, In-App Browser tab option, System Default, and Return to Chat in `in_app_browser_ui.rs`. | [Client](crates/crangram-client/tests/transfers/parity_wave3c.rs) · [UI](crates/crangram-ui/tests/parity_wave3c.rs) |
| Reopen an in-app browser tab | Tested | Reopenable in-app browser tabs (`WebViewWithController`) with Back/Forward history stack, download log, Mini App `web_app_open_link` tab tracking, and floating reopen dock in `in_app_browser.rs` + `in_app_browser_ui.rs`. | [Client](crates/crangram-client/tests/transfers/parity_wave3c.rs) · [UI](crates/crangram-ui/tests/parity_wave3c.rs) |

</details>

### Links and external sharing

<details>
<summary>10 checks · D09 X04</summary>

[Links](https://core.telegram.org/api/links) · [Invites](https://core.telegram.org/api/invites) · [Attach](https://core.telegram.org/api/bots/attach) · [Clients and source](https://telegram.org/apps)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Open a public post or topic link | Tested | The directory recognizes the exact post target. | [UI](crates/crangram-ui/tests/directory_search.rs) · [Client](crates/crangram-client/tests/deep_links.rs) |
| Preview an invite before joining | Tested | The preview distinguishes membership, ordinary invites and subscription terms. A free join needs the current invitation. | [UI](crates/crangram-ui/tests/deep_link_preview.rs) · [Client](crates/crangram-client/tests/transfers/deep_link_preview.rs) |
| Review a bot, sticker or story link | Tested | The client resolves supported targets before navigation. | [Client](crates/crangram-client/tests/transfers/deep_link_preview.rs) |
| Review folder and share links | Tested | The preview keeps the intended action visible. | [UI](crates/crangram-ui/tests/deep_link_preview.rs) |
| Preview a proxy without exposing credentials | Tested | The dialog uses redacted details. | [UI](crates/crangram-ui/tests/deep_link_preview.rs) |
| Paste a file into the active composer | Tested | Search ignores the paste and the composer accepts it once. | [UI](crates/crangram-ui/tests/search_paste.rs) |
| Drop files from the desktop | Device | [Cranpose #4185](https://github.com/samoylenkodmitry/Cranpose/pull/4185) separates native shares from drops. A drop on a chat row opens recipient review. A drop outside a chat asks for a recipient. The composer uses the topic and reply selected before file access. Check mixed files on desktop and mobile. | [UI](crates/crangram-ui/tests/search_paste.rs) |
| Paste an image or styled clipboard text | Device | [Paste](crates/crangram-ui/src/paste_handler.rs) captures the reply and delivery options before reading files. A lock or account change cancels the pending send. Native share review keeps unsent items for the same account after unlock. Check actual OS clipboard formats and preserved entities. | [UI](crates/crangram-ui/tests/composer_and_multiselect.rs) |
| Share into CranGram from another app | Device | The picker offers Saved Messages before history loads. A forum opens a [vertical topic picker](crates/crangram-ui/src/incoming_share_sheet/topics.rs) with search and paging. The picker includes closed topics only for their owners or topic managers. The [upload](crates/crangram-client/tests/transfers/offline_composer/media.rs) uses the same confirmed topic as the text. A change to the open composer leaves that choice intact. You can edit shared text or remove individual items before sending. Change chat and Cancel act on the current review. Later items wait for their own review. Cancel stops pending reads. Retry starts at the failed item. [Android 0.1.44](https://github.com/samoylenkodmitry/crangram/issues/52#issuecomment-8291164815) registered for shares but dropped plain text. [Cranpose #4179](https://github.com/samoylenkodmitry/Cranpose/pull/4179) delivers text from Android intents. Check mixed shares, keyboard focus and cancellation on the next APK. | [UI](crates/crangram-ui/tests/chat_translate_and_incoming_share.rs) · [Client](crates/crangram-client/tests/transfers/transcribe_translate.rs) |
| Open registered links from another app | Device | Android, Apple and [Linux](platform/linux/dev.cranpose.crangram.desktop) declare `tg://`. The [Windows launcher](apps/crangram-app/src/lib.rs) offers `tg` through [Cranpose #4165](https://github.com/samoylenkodmitry/Cranpose/pull/4165). The release workflow checks [GIO launch](scripts/release/check_linux_links.py) with and without a link. Android also requests Telegram web links. The [settings router](crates/crangram-client/src/deep_link/settings.rs) opens supported sections or the closest available parent. [Samsung 0.1.44](https://github.com/samoylenkodmitry/crangram/issues/52#issuecomment-8291164815) opened the settings confirmation from warm and cold starts. Continue opened Settings. Desktop associations still need checks. | [Manifest checks](scripts/ci/test_incoming_links.py) · [UI](crates/crangram-ui/tests/notification_taps.rs) |

</details>

### Appearance and accessibility

<details>
<summary>19 checks · X01–X04</summary>

[Themes](https://core.telegram.org/api/themes) · [Wallpapers](https://core.telegram.org/api/wallpapers) · [Power saving](https://telegram.org/blog/power-saving) · [Mobile design](https://telegram.org/blog/new-design-ai-summaries) · [iOS client](https://github.com/TelegramMessenger/Telegram-iOS) · [Android client](https://github.com/TelegramMessenger/Telegram-Android) · [Desktop client](https://github.com/telegramdesktop/tdesktop)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Review a private payment on a narrow screen | Tested | The composer keeps the payment controls above the bottom safe area at 320 points. | [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Change chat wallpaper or theme | Tested | The profile applies local or Telegram wallpaper settings. | [UI](crates/crangram-ui/tests/appearance_prefs.rs) |
| Keep a shader background after restart | Tested | The Lake and Marble shaders persist across restarts. The tint also persists. | [UI](crates/crangram-ui/tests/backgrounds.rs) |
| Switch between Clear and Tinted glass | Tested | The app remembers the chosen glass after restart. Each style retains its own slider values. | [Settings](crates/crangram-ui/tests/glass_tuning.rs) |
| Adjust one glass surface | Tested | The editor saves per-surface changes and provides comparison and reset. | [UI](crates/crangram-ui/tests/glass_tuning.rs) |
| Respond to a touch on glass | Tested | The touch test exercises buttons, bars and bubbles. | [UI](crates/crangram-ui/tests/glass_touch.rs) |
| Match a highlight to a grouped message | In v0.1.21 | The message and album glass follow the smaller corners on the sender’s side. The highlight uses the same outline. | [UI](crates/crangram-ui/tests/glass_touch.rs) · [Cranpose](https://github.com/samoylenkodmitry/Cranpose/pull/4064) |
| Scroll under translucent folder tabs | Tested | The list test checks blur behind the tabs. | [UI](crates/crangram-ui/tests/chat_list.rs) |
| Fade chat content at the upper edge | Tested | Scrolling chat rows fade under the header alone. The bottom edge stays clear. | [UI](crates/crangram-ui/tests/chat_list.rs) |
| Keep the discussion header legible | Tested | The refresh control retains its frosted backing. | [UI](crates/crangram-ui/tests/discussion.rs) |
| Cover content beneath calendars | Tested | History and send calendars blur underlying text. | [UI](crates/crangram-ui/tests/chat_menu.rs) |
| Use the full video viewport | Tested | The player background reaches beneath system bars. | [UI](crates/crangram-ui/tests/media_playback.rs) |
| Change text size or reduced motion | Tested | Appearance controls dispatch scale, motion and transparency choices. The [wallpaper](crates/crangram-ui/src/tide.rs) uses Cranpose frame times and rests when ripples settle. Reduce Motion stops the wallpaper clock, typing dots, spoiler shimmer and incoming call pulse. Call controls stay available. The latest [ringing regression](crates/crangram-ui/tests/call_ringing.rs) has source review only. | [UI](crates/crangram-ui/tests/appearance_prefs.rs) |
| Use a phone with the keyboard visible | Device | The [registration form](crates/crangram-ui/src/registration_form.rs) moves keyboard focus through the name fields to terms or account creation. The user must still choose Create account. Server errors receive focus above the form. Check safe areas and the bottom action at the largest text size. | [UI](crates/crangram-ui/tests/sign_in.rs) |
| Navigate with VoiceOver or TalkBack | Device | [Samsung 0.1.44](https://github.com/samoylenkodmitry/crangram/issues/52#issuecomment-8291164815) exposed All Chats as selected in the accessibility tree. Personal and Unread were unselected. Folder, profile and effects tabs expose selection through Cranpose. The [folder editor](crates/crangram-ui/tests/folders.rs) labels its peer tabs and moves focus to a conflict warning before the reload action. The [privacy editor](crates/crangram-ui/src/privacy_dialog.rs) returns focus to the previous category. Categories expose audience and exception counts. People and groups have [checkbox states](crates/crangram-ui/tests/privacy.rs). The tree check covers folder selection only. Verify announcements and focus after dismissal on updated devices. | [Folders](crates/crangram-ui/tests/chat_list.rs) · [Profile](crates/crangram-ui/tests/albums_and_info.rs) · [Effects](crates/crangram-ui/tests/effects_dice_emoji.rs) · [Topics](crates/crangram-ui/tests/forum_topics.rs) |
| Navigate all screens with a keyboard | Tested | Deterministic pane focus order (`F6`/`Shift+F6`/`Alt+Left`/`Alt+Right`), `Ctrl+/` / `F1` shortcut hints overlay, full-stack `Escape` dismissal, and prior focus restoration in `keyboard_nav.rs` + `app.rs`. | [UI](crates/crangram-ui/tests/parity_wave3c.rs) |
| Use power saving mode | Tested | Appearance & Accessibility exposes battery-threshold (`Off` / `10%` / `20%` / `30%` / `Always`) and thermal power-saving rules driven by Cranpose `rememberPowerState()` with independent toggles for animations, inline GIF autoplay, and animated video stickers. | [UI](crates/crangram-ui/tests/power_night_media_markdown.rs) |
| Switch the app icon | Tested | Appearance settings expose Cranpose's cross-platform `app_icon` service (`rememberAppIconState`, `set_app_icon`, `reset_app_icon`) handling immediate switches, pending OS confirmation updates, and unsupported platform notices. | [Cranpose #4069](https://github.com/samoylenkodmitry/Cranpose/pull/4069) · [UI](crates/crangram-ui/tests/parity_wave2.rs) |
| Switch automatically between day and night | Tested | Day & Night Theme switches automatically via Cranpose’s OS `SystemTheme` (`System`) or configurable schedule hours (`Scheduled`) alongside explicit Day/Night overrides. | [UI](crates/crangram-ui/tests/power_night_media_markdown.rs) |

</details>

### Connectivity and platform integration

<details>
<summary>11 checks · A12 E10 X04–X07</summary>

[Clients and source](https://telegram.org/apps) · [Proxy settings](https://core.telegram.org/proxy) · [Export](https://core.telegram.org/api/takeout) · [Import](https://core.telegram.org/api/import) · [Watch apps](https://telegram.org/blog/watch-apps-and-more)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Choose a proxy for each network | Tested | The client validates, saves and redacts proxy settings. | [UI](crates/crangram-ui/tests/proxy_diagnostics.rs) · [Client](crates/crangram-client/tests/transfers/proxy_diagnostics.rs) |
| Recover from stale peer access | Tested | The diagnostics path can refresh access and retry. | [Client](crates/crangram-client/tests/transfers/proxy_diagnostics.rs) |
| Export account data | Tested | The UI dispatches export, progress and cancellation. | [UI](crates/crangram-ui/tests/data_portability.rs) · [Client](crates/crangram-client/tests/transfers/data_portability.rs) |
| Browse an offline export | Tested | HTML exports ship a self-contained sidebar chat index and local search, and the in-app offline export browser opens and searches saved `crangram-export.json` and Telegram Desktop `result.json` archives. | [UI](crates/crangram-ui/tests/data_portability.rs) · [Client](crates/crangram-client/tests/transfers/data_portability.rs) |
| Import a supported message history | Tested | The import screen handles progress and cancellation. | [UI](crates/crangram-ui/tests/data_portability.rs) |
| Minimize the desktop app to a tray | Partial | Cranpose registers a tray menu. Check minimize and restore on each desktop. | [UI](crates/crangram-ui/tests/desktop_host_and_webview.rs) · [#142](https://github.com/samoylenkodmitry/crangram/pull/142) |
| Show unread counts on the app icon | Device | The badge counts unread items outside muted or archived chats. Check launcher and dock updates on devices. | [UI](crates/crangram-ui/tests/cranpose_native_parity.rs) · [#140](https://github.com/samoylenkodmitry/crangram/pull/140) |
| Pop a chat into another window | Device | The desktop menu opens a separate chat window and preserves the current topic. Check window focus on each desktop. | [UI](crates/crangram-ui/tests/desktop_host_and_webview.rs) · [#142](https://github.com/samoylenkodmitry/crangram/pull/142) |
| Use a watch companion | Tested | Cranpose `wearable` supports recent chats and quick replies. The [phone](crates/crangram-client/src/client/watch_companion.rs) now reports local command failures and keeps watch reads independent of the open topic. Android packages up to v0.1.44 lack the Wear OS link. The [Android build](platform/android/app/build.gradle.kts) now includes it. These changes need device checks. | [UI](crates/crangram-ui/tests/watch_companion.rs) · [Client](crates/crangram-client/tests/transfers/watch_companion.rs) |
| Upgrade an existing installation | Device | The Samsung retained the signed-in session from 0.1.19 to 0.1.25 and [again to 0.1.44](https://github.com/samoylenkodmitry/crangram/issues/52#issuecomment-8291164815) on Android 13. The [queue migration](crates/crangram-client/src/audio_queue.rs) separates production and test accounts. Other platforms and individual data migrations still need checks. | [Samsung upgrade](https://github.com/samoylenkodmitry/crangram/issues/52#issuecomment-8274732113) |
| Browse a large history under memory pressure | Device | Cranpose [memory pressure events](crates/crangram-client/src/client/data_usage.rs) release replaceable effect previews. Chats and comments use a direct scroll for distant rows. Tests cover jumps and reply returns across 10,000 messages without losing the draft. The [client](crates/crangram-client/src/client/signals.rs) waits for socket events, media demand or the next deadline through coroflow. Measure idle wakeups, startup, frame times and cache growth on devices under memory pressure. | [History](crates/crangram-ui/tests/large_history.rs) |

</details>

### Premium and payment flows

<details>
<summary>90 checks · E01–E03</summary>

[Premium](https://core.telegram.org/api/premium) · [Payments](https://core.telegram.org/api/payments) · [Stars](https://core.telegram.org/api/stars) · [Paid media](https://core.telegram.org/api/paid-media) · [Paid messages](https://core.telegram.org/api/paid-messages) · [Subscriptions](https://core.telegram.org/api/subscriptions) · [Paid posts](https://telegram.org/blog/checklists-suggested-posts)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Compare Standard and Premium limits | Tested | Settings requests the [account configuration](https://core.telegram.org/api/config) on demand. CranGram compares up to 22 limits, including chats per folder and stories per week. It shows the plan when known and skips incomplete or ambiguous pairs. Retry requests fresh data. | [Client](crates/crangram-client/tests/transfers/account_limits.rs) · [Settings](crates/crangram-ui/tests/profile_media.rs) |
| See Telegram’s file size limit | Tested | The comparison converts the server’s part counts to a maximum file size using Telegram’s [largest upload part](https://core.telegram.org/api/files#uploading-files). Actual transfers also depend on the device and sender. | [Client](crates/crangram-client/tests/transfers/account_limits.rs) · [Settings](crates/crangram-ui/tests/profile_media.rs) |
| Verify Premium limits with eligible accounts | Eligibility | Check enforcement for file uploads, accounts, folders and pinned chats. | — |
| Manage a subscription | Eligibility | Check renewal, cancellation and the storefront for the selected platform. | — |
| Preview a Premium gift code | Tested | Both [link formats](https://core.telegram.org/api/links#premium-giftcode-links) request a [read-only check](https://core.telegram.org/method/payments.checkGiftCode). The sheet shows the duration, original recipient and redemption status. The preview omits the gift code. | [Client](crates/crangram-client/tests/transfers/deep_link_preview.rs) · [Sheet](crates/crangram-ui/tests/deep_link_preview.rs) |
| Review a gift before redemption | Tested | [Gifts can change hands](https://core.telegram.org/api/giveaways). The sheet warns about a different original recipient. Cancel returns to the preview. Changing the account or preview invalidates a pending confirmation. | [Sheet](crates/crangram-ui/tests/deep_link_preview.rs) · [Client](crates/crangram-client/tests/transfers/deep_link_preview.rs) |
| Apply a Premium gift to the current account | Tested | A final tap sends one [redemption request](https://core.telegram.org/method/payments.applyGiftCode). An account update refreshes the profile, limits and effect picker even after the sheet closes. A disconnect requires another check. | [Client](crates/crangram-client/tests/transfers/deep_link_preview.rs) · [Sheet](crates/crangram-ui/tests/deep_link_preview.rs) |
| Redeem or send a gift subscription | Eligibility | Verify redemption and subscription dates on an eligible account. CranGram still needs purchases of Premium subscriptions as gifts. | — |
| Choose a profile status from Telegram | Tested | Settings loads [suggestions](https://core.telegram.org/method/account.getDefaultEmojiStatuses) or [recent statuses](https://core.telegram.org/method/account.getRecentEmojiStatuses) on demand. The picker resolves emoji documents in Telegram order and ignores late results from another list. | [Client](crates/crangram-client/tests/transfers/extended_profile.rs) · [Picker](crates/crangram-ui/tests/extended_profile.rs) |
| Set, time or clear a custom emoji status | Tested | The date and time picker sets an optional [expiry](https://core.telegram.org/constructor/emojiStatus). Set Emoji Status applies the selection. Clear removes the status. Invalid dates and zero IDs trigger no request. | [UI](crates/crangram-ui/tests/extended_profile.rs) · [Client](crates/crangram-client/tests/transfers/extended_profile.rs) |
| Refresh and expire a visible profile status | Tested | The client accepts [status updates](https://core.telegram.org/constructor/updateUserEmojiStatus) from other sessions. A virtual clock tests expiration while the profile stays open. | [UI](crates/crangram-ui/tests/extended_profile.rs) · [Client](crates/crangram-client/tests/transfers/extended_profile.rs) |
| Choose a [collectible status](https://core.telegram.org/method/account.getCollectibleEmojiStatuses) | Tested | The picker lists eligible gifts by name and edition. Two gifts can share an image. A tap selects one edition. The account changes only after Save. | [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Wear a [gift](https://core.telegram.org/constructor/inputEmojiStatusCollectible) until a chosen time | Tested | CranGram sends the gift ID with an optional expiry. The client rejects a stale list, a preview document ID and an elapsed expiry. | [Client](crates/crangram-client/tests/transfers/extended_profile.rs) |
| Set an animated emoji status | Eligibility | Verify Premium access, collectible artwork and cross-device expiration on a real account. | — |
| Preview an invoice | Partial | [Invoice cards](https://core.telegram.org/constructor/messageMediaInvoice) show the total in currency units or Stars. They identify test invoices and shipping address requests. Unpaid cards open an order review. Eligible orders offer [saved methods](https://core.telegram.org/api/payments#3-6-using-saved-payment-credentials) after delivery selection. A saved method requires the Telegram two-step password. The [provider form](crates/crangram-ui/src/checkout/provider.rs) offers a new method through a [WebView event](https://core.telegram.org/api/web-events). The [client](crates/crangram-client/src/client/checkout/provider.rs) blocks duplicate charges after a lost reply. Provider interoperability, settlement and refunds need live checks. | [Prices](crates/crangram-client/tests/media_playback.rs) · [Checkout guard](crates/crangram-ui/tests/bot_interactions.rs) |
| View an invoice product photo | Tested | View product photo requests [Telegram web file](https://core.telegram.org/method/upload.getWebFile) parts from the configured data center. A separate tap allows an [HTTPS seller photo](https://core.telegram.org/constructor/webDocumentNoProxy). Neither action opens checkout. | [Client](crates/crangram-client/tests/transfers/invoice_photos.rs) · [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Retry a product photo | Tested | The client rejects incomplete parts and changed sizes. Retry starts from the first byte. A late response cannot replace the picture on an edited invoice. | [Photo transfers](crates/crangram-client/tests/transfers/invoice_photos.rs) |
| Receive protected media on an older invoice | Tested | A [delivery update](https://core.telegram.org/constructor/updateMessageExtendedMedia) replaces the locked preview on the matching invoice. The protected viewer opens the original. The purchase button disappears. | [Delivery](crates/crangram-client/tests/transfers/invoice_photos.rs) |
| Review an unpaid invoice | Tested | Review order requests the [payment form](https://core.telegram.org/method/payments.getPaymentForm) for the selected message. The dialog identifies test orders and recurring payments. | [Client](crates/crangram-client/tests/transfers/checkout.rs) · [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Identify the payment provider before sharing details | Tested | The review matches the [provider ID](https://core.telegram.org/constructor/payments.paymentForm) to a bot in the form. A missing or flagged identity leaves the contact warning in place. The initial review hides the provider URL and saved card labels. | [Client](crates/crangram-client/tests/transfers/checkout.rs) · [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Check item prices and discounts | Tested | The client checks the sum of signed line items against the original currency and amount. A changed price requires a new review. | [Invoice checks](crates/crangram-client/tests/transfers/checkout.rs) |
| Review details before sharing | Tested | The form names the merchant. The buyer can edit the fields before sending. The [validation request](https://core.telegram.org/method/payments.validateRequestedInfo) includes only requested fields and disables saving. | [Consent](crates/crangram-ui/tests/bot_interactions.rs) · [Request](crates/crangram-client/tests/transfers/checkout.rs) |
| Compare delivery options | Tested | The buyer selects a shipping option and sees the updated total. Editing the details invalidates the quote. Duplicate option IDs and overflowing totals fail validation. | [Options](crates/crangram-client/tests/transfers/checkout.rs) · [Selection](crates/crangram-ui/tests/bot_interactions.rs) |
| Leave an order review | Tested | Closing the dialog or changing chats clears the review. Deleting the invoice dismisses the form even if the server reply arrives later. | [Client](crates/crangram-client/tests/transfers/checkout.rs) · [Dismissal](crates/crangram-ui/tests/bot_interactions.rs) |
| Confirm a one-time [Stars invoice](https://core.telegram.org/method/payments.sendStarsForm) | Tested | The review identifies the bot and the amount. The confirmation screen offers Cancel. Only the current confirmation can submit the payment. Recurring invoices and orders with extra terms stay in review. | [UI](crates/crangram-ui/tests/bot_interactions.rs) · [Client](crates/crangram-client/tests/transfers/checkout/stars.rs) |
| Handle a changed price or low balance | Tested | An expired or changed form requires a new review. A low balance has a separate message. CranGram never resubmits automatically. | [Client](crates/crangram-client/tests/transfers/checkout/stars.rs) |
| Close a submitted order or lose the reply | Tested | Closing the dialog leaves the submitted request intact. The current session blocks a second submission after success or an uncertain result. Telegram updates can refresh an already visible balance. | [Client](crates/crangram-client/tests/transfers/checkout/stars.rs) · [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Verify Stars delivery and provider payments | Eligibility | [Saved methods](https://core.telegram.org/api/payments#3-6-using-saved-payment-credentials) support one-time orders after a price and delivery review. [Hosted entry](crates/crangram-client/src/client/checkout/provider/gateway.rs) only accepts a response tagged for the active form. The buyer must confirm the method and price. Check settlement, refunds and external verification with an eligible account. | [Review](crates/crangram-ui/src/checkout/provider.rs) · [Authorization](crates/crangram-client/src/client/checkout/provider.rs) |
| Open an existing payment receipt | Tested | Receipt requests the message ID from the paid invoice. The Buy button cannot load a receipt. | [Client](crates/crangram-client/tests/transfers/bot_interactions.rs) · [Dialog](crates/crangram-ui/tests/bot_interactions.rs) |
| Review a card receipt | Tested | The dialog shows the test label, payment time and exact total. It can show the tip and shipping method. It omits the address and card label. | [Provider response](crates/crangram-client/tests/transfers/bot_interactions.rs) · [Dialog](crates/crangram-ui/tests/bot_interactions.rs) |
| Identify a Stars payment | Tested | The client reads the transaction ID and amount from a [Stars receipt](https://core.telegram.org/constructor/payments.paymentReceiptStars). It rejects conflicting currencies. | [Stars receipt](crates/crangram-client/tests/transfers/bot_interactions.rs) |
| Retry a receipt or open its message | Tested | Retry requests the same invoice. View message closes the dialog and jumps to the receipt in the original chat. | [Navigation](crates/crangram-ui/tests/bot_interactions.rs) |
| Recognize a payment or refund in a chat | Tested | Service messages identify payments and renewals. A refund shows its amount without the payment payload. | [Service messages](crates/crangram-client/tests/media_playback.rs) |
| Contact the merchant from a receipt | Tested | Contact seller opens the invoice bot when its identity matches the receipt. The dialog suggests [`/paysupport`](https://core.telegram.org/bots/payments-stars) for Stars or [`/support`](https://core.telegram.org/bots/payments) for provider payments. The action sends no message. | [Merchant](crates/crangram-client/tests/transfers/bot_interactions.rs) · [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Request a refund | Eligibility | The buyer can contact the seller from a receipt. The seller handles the request. Live processing and confirmation remain unverified. | — |
| Reveal a Stars balance | Tested | My Stars requests the signed-in account’s [balance](https://core.telegram.org/constructor/starsAmount) on demand. It preserves fractional and negative amounts. | [Amounts](crates/crangram-client/tests/transfers/stars_balance.rs) · [Settings](crates/crangram-ui/tests/profile_media.rs) |
| Refresh a balance during an incoming update | Tested | A new Stars update wins over a late response. An update in a different currency leaves the balance unchanged. | [Update order](crates/crangram-client/tests/transfers/stars_balance.rs) |
| Recover a balance after a failed request | Tested | A failed request offers Retry. An unavailable balance never appears as zero. | [Disconnect](crates/crangram-client/tests/transfers/stars_balance.rs) · [Retry](crates/crangram-ui/tests/profile_media.rs) |
| Load older Stars transactions | Tested | Stars history uses the server cursor. Retry preserves earlier rows and the correct cursor. The error stays inside Settings. | [Pagination](crates/crangram-client/tests/transfers/stars_history.rs) · [Settings](crates/crangram-ui/tests/profile_media.rs) |
| Distinguish a refund from a charge | Tested | A pending entry can change status. A refund keeps its own row even when the two entries share an ID. | [History](crates/crangram-client/tests/transfers/stars_history.rs) · [Rows](crates/crangram-ui/tests/profile_media.rs) |
| Switch accounts after viewing Stars | Tested | Starting another account clears the balance, transaction history and subscriptions. | [Balance](crates/crangram-client/tests/transfers/stars_balance.rs) · [History](crates/crangram-client/tests/transfers/stars_history.rs) |
| Inspect Stars subscriptions | Tested | My Stars lists the price per billing period and the end date. It shows canceled renewals and insufficient funds. Failed requests preserve earlier entries. [Subscriptions](https://core.telegram.org/method/payments.getStarsSubscriptions) use a separate page cursor. | [Client](crates/crangram-client/tests/transfers/stars_subscriptions.rs) · [Settings](crates/crangram-ui/tests/profile_media.rs) |
| [Stop automatic renewal](https://core.telegram.org/method/payments.changeStarsSubscription) | Tested | My Stars shows the date when access ends before confirmation. A canceled review and a newer subscription page both invalidate the old request. | [Client](crates/crangram-client/tests/transfers/stars_subscriptions.rs) |
| Resume a Stars subscription | Tested | The review shows the recurring cost. A successful change requests the latest terms. An expired period or a cancellation by the bot prevents reactivation. | [Client](crates/crangram-client/tests/transfers/stars_subscriptions.rs) · [Settings](crates/crangram-ui/tests/profile_media.rs) |
| [Rejoin from My Stars](https://core.telegram.org/method/payments.fulfillStarsSubscription) | Tested | The account can restore eligible channel access during a paid period. A canceled renewal stays canceled. | [Client](crates/crangram-client/tests/transfers/stars_subscriptions.rs) · [Settings](crates/crangram-ui/tests/profile_media.rs) |
| Recover from a refused renewal change | Tested | A refusal or lost reply preserves the last known terms. A fresh page is required before another attempt. | [Client](crates/crangram-client/tests/transfers/stars_subscriptions.rs) |
| Buy Stars | Eligibility | Purchases remain unavailable. Check storefront eligibility and confirmation before enabling a purchase. | — |
| Inspect a locked post | Tested | A [preview](https://core.telegram.org/constructor/messageExtendedMediaPreview) shows the Stars price. Individual previews can show duration and size. Locked posts and mixed sets have no media download target. | [Extraction](crates/crangram-client/tests/media_playback.rs) |
| Inspect a locked album | Tested | The post shows one total price. Each item shows its type and available details in Telegram order. CranGram renders inline [thumbnails](https://core.telegram.org/constructor/messageExtendedMediaPreview) without opening a gallery or requesting the original. | [UI](crates/crangram-ui/tests/ux_gallery_profiles.rs) · [Extraction](crates/crangram-client/tests/media_playback.rs) |
| Refresh album previews | Tested | An update for the same protected post can refresh the inline previews. An update with a different item count leaves the album intact. | [Client](crates/crangram-client/tests/transfers/paid_media.rs) |
| View a full paid photo or video | Tested | A single photo or video from Telegram uses the existing media controls. The photo viewer hides Save and Share. | [Transfer targets](crates/crangram-client/tests/media_playback.rs) · [Gallery](crates/crangram-ui/tests/ux_gallery_profiles.rs) |
| Open an unlocked album photo | Tested | The gallery loads the selected original. A swipe or thumbnail tap changes the file within the same post. A late close from the previous page cannot cancel the new request. Save and Share stay hidden. | [Client](crates/crangram-client/tests/transfers/paid_media.rs) · [Gallery](crates/crangram-ui/tests/ux_gallery_profiles.rs) |
| Play a video in a mixed paid album | Tested | The client waits for a complete [album](https://core.telegram.org/api/paid-media). The gallery opens the selected video in the Cranpose player. Offline tests cover the player request and seeking through simulated file parts. Device playback remains unverified. | [Stream](crates/crangram-client/tests/transfers/paid_media.rs) · [Player](crates/crangram-ui/tests/ux_gallery_profiles.rs) |
| Replace an open paid preview | Tested | A [server update](https://core.telegram.org/constructor/updateMessageExtendedMedia) replaces the matching single preview in the current chat and keeps content protection. | [In-memory server](crates/crangram-client/tests/transfers/paid_media.rs) |
| Recover an unlock missed during a disconnect | Tested | The conversation batches visible previews from before the disconnect into a [refresh request](https://core.telegram.org/method/messages.getExtendedMedia). The client skips fresh posts and respects Telegram’s [per-message interval](https://core.telegram.org/api/paid-media). This check covers a single photo in a running session. | [Client](crates/crangram-client/tests/transfers/paid_media.rs) · [UI](crates/crangram-ui/tests/ux_gallery_profiles.rs) |
| Review [a locked post](https://core.telegram.org/api/paid-media#viewing-paid-media) before spending Stars | Tested | Review purchase opens the form for this message. An eligible form must identify a merchant and match the original Stars amount. A different seller in a private chat blocks confirmation. | [UI](crates/crangram-ui/tests/ux_gallery_profiles.rs) · [Client](crates/crangram-client/tests/transfers/paid_media.rs) |
| Receive the media after payment | Tested | The viewer requires the original media in a matching Telegram update. A payment result alone keeps the preview locked. An unlock from a second session dismisses an open confirmation. | [Client](crates/crangram-client/tests/transfers/paid_media.rs) |
| Verify paid media on a live account | Eligibility | Check real channel seller forms, cancellation and delivery. The client requires an identified bot or broadcast channel. | — |
| Check the private message price | Tested | The composer shows the [account-specific price](https://core.telegram.org/api/paid-messages) in Stars. A new price during lookup invalidates an older waiver. | [Client](crates/crangram-client/tests/transfers/contact_policy.rs) · [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Send without a fee after a waiver | Tested | An explicit zero price restores the draft. The outgoing text request carries no spending authorization. | [Client](crates/crangram-client/tests/transfers/contact_policy.rs) · [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Check a [Premium contact requirement](https://core.telegram.org/api/privacy) | Tested | The private chat checks the full profile before blocking contact. An eligible account can use the composer. Ordinary chats skip the extra lookup. | [Client](crates/crangram-client/tests/transfers/contact_policy.rs) |
| Retry a private contact check | Tested | A failed lookup or a response for another user keeps sending disabled. Retry preserves the draft. Repeated requests share a lookup. | [Client](crates/crangram-client/tests/transfers/contact_policy.rs) · [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Check a channel message fee | Tested | CranGram checks the [subscriber price](https://core.telegram.org/api/paid-messages) when the composer opens. A zero price lets this account send for free. Unverified prices cannot authorize spending. | [Client](crates/crangram-client/tests/transfers/channel_direct_messages.rs) |
| Confirm one channel message | Tested | Review the recipient, text and Stars charge. Cancel keeps the draft. A price change dismisses the old review. | [UI](crates/crangram-ui/tests/channel_direct_messages.rs) |
| Limit a channel payment to one send | Tested | Only explicit confirmation adds a Stars limit to the request. A stale approval cannot fund a new send. Telegram price errors trigger a new lookup without resending. | [Client](crates/crangram-client/tests/transfers/channel_direct_messages.rs) |
| Review a private text | Tested | The review shows the recipient, draft and maximum Stars cost. Cancel preserves the text. A price change closes the review. | [Private chat](crates/crangram-ui/tests/bot_interactions.rs) |
| Confirm a private text | Tested | The signed-in account can authorize one formatted text at the current price. The client checks the recipient again. Reused approvals and approvals from a closed chat cannot spend Stars. | [Client](crates/crangram-client/tests/transfers/contact_policy.rs) |
| Handle a payment refusal | Tested | A price increase requires a fresh check. A low balance or an unrelated receipt leaves the draft intact. The client never stores a reusable payment approval in the outbox. | [Client](crates/crangram-client/tests/transfers/contact_policy.rs) |
| Read a [delivery fee](https://core.telegram.org/api/paid-messages) in channel inbox history | Tested | Each message shows the amount Telegram reports for delivery. A proposed post price alone produces no fee label. | [UI](crates/crangram-ui/tests/channel_direct_messages.rs) · [Client](crates/crangram-client/tests/transfers/channel_direct_messages.rs) |
| Review private media fees | Tested | The private composer opens the photo and video editor. The review names each file and shows the recipient, fee per item and total. Cancel returns to editing. | [UI](crates/crangram-ui/tests/album_composer.rs) |
| Approve a [single attachment](https://core.telegram.org/method/messages.sendMedia) | Tested | A single photo keeps its caption and silent delivery setting. A price change during upload stops delivery. A server price rejection requires a new review. | [Client](crates/crangram-client/tests/transfers/contact_policy.rs) |
| Limit the cost of an [album](https://core.telegram.org/method/messages.sendMultiMedia) | Tested | A two-item album at 7 Stars per item allows 14 Stars. The client rejects an overflowing total. A caption change cancels the previous approval. | [Client](crates/crangram-client/tests/transfers/contact_policy.rs) |
| Check paid album delivery | Tested | A repeated confirmation cannot start a second batch. Missing receipts leave the items in the editor. The client asks the sender to check the chat before another payment. | [Client](crates/crangram-client/tests/transfers/contact_policy.rs) |
| Review original files in a private chat | Tested | A single file uses one payment limit. A document group uses the total for all items. The request preserves the selected order and captions. | [Client](crates/crangram-client/tests/transfers/contact_policy.rs) |
| Review [forwarding fees](https://core.telegram.org/method/messages.forwardMessages) | Tested | The review names each recipient and shows the price or free status. CranGram counts each album item once and removes duplicate destinations. | [UI](crates/crangram-ui/tests/forwarding.rs) · [Client](crates/crangram-client/tests/transfers/forwarding.rs) |
| Include a comment in a paid forward | Tested | The review includes one extra fee for a comment. CranGram limits the two charges separately and warns if Telegram omits any paid receipt. | [Client](crates/crangram-client/tests/transfers/forwarding.rs) |
| Cancel a paid forward | Tested | Cancel and chat changes invalidate approval. A second tap cannot repeat the payment. Free recipients receive no Stars charge. | [Client](crates/crangram-client/tests/transfers/forwarding.rs) · [UI](crates/crangram-ui/tests/forwarding.rs) |
| Schedule attachments in a private chat with a per-message fee | Tested | The review shows delivery time and total Stars. A changed time invalidates approval. Missing or mismatched confirmations preserve the draft. Live billing and delivery need verification. | [Client](crates/crangram-client/tests/transfers/contact_policy.rs) · [Review](crates/crangram-ui/tests/album_composer.rs) |
| Send a paid message | Partial | Private chats support text, attachments and forwards. The channel inbox supports text. Live billing needs an eligible account. | [Private text](crates/crangram-client/tests/transfers/contact_policy.rs) · [Inbox](crates/crangram-client/tests/transfers/channel_direct_messages.rs) |
| Read a [Star reaction total](https://core.telegram.org/constructor/messageReactions) | Tested | A post shows the Stars total separately from the free star emoji. It shows your amount when Telegram supplies it. Free reactions leave that amount intact. | [Client](crates/crangram-client/tests/transfers/reactions.rs) · [UI](crates/crangram-ui/tests/reactions.rs) |
| Review a [paid reaction](https://core.telegram.org/api/reactions#paid-reactions) | Tested | An eligible channel post offers a review of the amount and leaderboard identity. The client checks the remaining post limit and rejects stale or duplicate approvals. | [Client](crates/crangram-client/tests/transfers/reactions/star_review.rs) · [UI](crates/crangram-ui/tests/reactions/star_review.rs) |
| Undo a Star reaction | Tested | The user can undo for five seconds after confirmation. Closing the dialog or losing the post cancels a pending contribution. | [Client](crates/crangram-client/tests/transfers/reactions/star_review.rs) · [UI](crates/crangram-ui/tests/reactions/star_review.rs) |
| Change Star visibility | Tested | A contributor can choose anonymity, their account or an eligible channel. A visibility edit sends no Stars. | [Client](crates/crangram-client/tests/transfers/reactions/star_review.rs) · [UI](crates/crangram-ui/tests/reactions/star_review.rs) |
| Verify a paid reaction on Telegram | Eligibility | An eligible account must confirm delivery, billing and leaderboard visibility across devices. | — |
| Review a [channel subscription](https://core.telegram.org/api/subscriptions) | Tested | The preview shows the recurring price and interval. The review explains automatic renewal. Cancel invalidates the payment step. | [UI](crates/crangram-ui/tests/deep_link_preview.rs) · [Client](crates/crangram-client/tests/transfers/deep_link_preview.rs) |
| Pay for a channel invite | Tested | Confirmation submits the form from the current invite once. The payment result opens the channel without an additional join request. | [Client](crates/crangram-client/tests/transfers/deep_link_preview.rs) |
| Recover from a failed subscription | Tested | A missing form blocks payment. A price mismatch requires a fresh invite check. A disconnect prompts a subscription check before another payment. | [Client](crates/crangram-client/tests/transfers/deep_link_preview.rs) |
| Rejoin during a paid period | Tested | Telegram can allow a former subscriber to rejoin at no cost. The button confirms membership without a payment request. | [UI](crates/crangram-ui/tests/deep_link_preview.rs) · [Client](crates/crangram-client/tests/transfers/deep_link_preview.rs) |
| Join a paid channel | Eligibility | Verify payment and access on an eligible account. Check renewal after leaving and rejoining. | [UI](crates/crangram-ui/tests/deep_link_preview.rs) |
| Identify a paid message refund | Tested | The receipt shows the number of refunded messages and the amount in Stars. | [Client](crates/crangram-client/tests/media_playback.rs) |

</details>

### Gifts and channel revenue

<details>
<summary>53 checks · E04 E06</summary>

[Gifts](https://core.telegram.org/api/gifts) · [Auctions](https://core.telegram.org/api/auctions) · [Giveaways](https://core.telegram.org/api/giveaways) · [Boost](https://core.telegram.org/api/boost) · [Sponsored messages](https://core.telegram.org/api/sponsored-messages) · [Revenue](https://core.telegram.org/api/revenue) · [Gift crafting](https://telegram.org/blog/crafting-android-design-and-more) · [Signed gifts](https://telegram.org/blog/welcome-messages-buttons-TG-13)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Read a Premium or Stars gift in chat | Tested | The receipt shows the duration or Stars count. It keeps redemption codes and payment references private. Gift notes with spoilers stay hidden. | [Client](crates/crangram-client/tests/media_playback.rs) · [UI](crates/crangram-ui/tests/bot_interactions.rs) |
| Read giveaway results and prizes | Tested | The service message distinguishes winners and unclaimed prizes. A Stars prize shows the amount. | [Client](crates/crangram-client/tests/media_playback.rs) |
| Read collectible transfers and refunds | Tested | The receipt shows the collectible name and number. A refund takes priority over a transfer. An expired offer has a separate label. | [Client](crates/crangram-client/tests/media_playback.rs) |
| Choose a [standard gift](https://core.telegram.org/api/gifts) | Tested | Eligible profiles offer Send Gift even without a public gallery. The catalog excludes unavailable designs. Auction entries open a separate review. Telegram can decline a locked design before checkout. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/purchase.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Review a gift with a message | Tested | The editor uses Telegram’s message limit. The sender can hide their name on the public profile or prepay an available upgrade. Review shows the recipient and total before confirmation. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/purchase.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Confirm a gift payment in Stars | Tested | A changed invoice invalidates the quote. An old confirmation cannot pay twice. A lost response prompts the sender to check Stars history. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/purchase.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Verify gift delivery on Telegram | Eligibility | Check message delivery and sender visibility on eligible accounts. Confirm the balance and any prepaid upgrade on the recipient’s device. | — |
| Open [public gifts](https://core.telegram.org/method/payments.getSavedStarGifts) on a user or channel profile | Tested | The list loads on request. The client omits hidden or refunded entries and private notes. A hidden sender stays anonymous. | [User](crates/crangram-client/tests/transfers/extended_profile/gifts.rs) · [Channel](crates/crangram-client/tests/transfers/chat_settings/linked_profile.rs) |
| Inspect a collectible | Tested | The list shows the name and number with public design details. It marks pinned and hosted gifts. The preview uses the embedded thumbnail when available. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Switch [gift collections](https://core.telegram.org/api/gifts#gift-collections) | Tested | Each selection starts at the top. More gifts uses that collection’s cursor. A retry keeps the selection. A late page cannot replace a different collection. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Verify a collectible profile from another account | Eligibility | Check visibility and theme selection. Collection management and full animation remain open. | — |
| Upgrade or craft a collectible | Eligibility | Check costs and irreversible changes before confirmation. | — |
| Browse the gift marketplace | Eligibility | CranGram still needs the resale catalog. Verify offers and withdrawal restrictions. | — |
| Browse collectible gifts | Tested | An eligible recipient’s marketplace lists designs with resale stock. Listings show individual editions and their Stars prices. A sold-out original design can still have resale offers. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/resale.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Sign a [marketplace gift](https://telegram.org/blog/welcome-messages-buttons-TG-13#signed-gifts-from-the-marketplace) | Tested | The sender can add a signature and a comment before reviewing the exact collectible and price. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/resale.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Confirm a resale invoice | Tested | A price change stops checkout. Only the current review can submit once. The client preserves the same recipient and attribution on the invoice. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/resale.rs) |
| Verify resale gift delivery | Eligibility | Verify delivery, sender visibility and refunds with eligible accounts. TON and on-chain offers remain outside this Stars checkout. | — |
| Open a [collectible auction](https://core.telegram.org/api/auctions) | Tested | The gift shop separates auction entries from fixed prices. The sheet shows the current round and the minimum for this account. An ended auction shows the average price. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/purchase/auction.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Open an [auction link](https://core.telegram.org/api/links#auction-links) | Tested | The preview checks the public slug and shows the current round or final price. It hides expired prices. Refresh loads new terms. Bidding still starts in the recipient’s profile. | [Preview](crates/crangram-ui/tests/deep_link_preview.rs) · [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/purchase/auction.rs) |
| Place a first bid | Tested | A bid can include a note and hide the sender on the profile. The payment form must match the requested Stars. Only confirmation submits the bid. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/purchase/auction.rs) |
| Raise a bid | Tested | The recipient stays fixed. The review shows the new total and the additional charge. A full second charge fails verification. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/purchase/auction.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Recheck a bid after an auction update | Tested | A new round price or returned bid invalidates pending consent. Older public updates cannot replace newer terms. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/purchase/auction.rs) |
| View gifts won at auction | Tested | The list shows each recipient and edition with the winning price and rank. It includes any note and sender privacy setting. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/purchase/auction.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Retry an award history request | Tested | A failed request offers Retry. Back returns to the selected auction and requests fresh terms. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/purchase/auction.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Verify live auctions | Eligibility | Verify charges, delivery and refunds with an eligible account. Active auction badges and recipient selection directly from a link remain open. | — |
| Choose a [collectible](https://core.telegram.org/api/gifts) for a user or channel | Tested | Users control collectible permissions separately. A [broadcast channel](https://core.telegram.org/constructor/channelFull) must allow gifts. The owner can page through eligible gifts. The picker skips refunded, hosted and time-locked items. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/transfer.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Review a [free gift transfer](https://core.telegram.org/method/payments.transferStarGift) | Tested | CranGram rechecks the saved gift before confirmation. The recipient gains ownership. Closing the review cancels the action. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/transfer.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Confirm a [transfer fee](https://core.telegram.org/constructor/inputInvoiceStarGiftTransfer) in Stars | Tested | A new fee or mismatched invoice cancels the review. Only the current confirmation can submit once. | [Client](crates/crangram-client/tests/transfers/extended_profile/gifts/transfer.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Verify a collectible transfer on Telegram | Eligibility | Verify recipient ownership on a second device. Check the sender’s Stars history after a paid transfer. | — |
| Review [boost slots](https://core.telegram.org/api/boost) from a channel or supergroup profile | Tested | Boost shows available slots and current assignments with expiry and cooldown times. | [Profile](crates/crangram-ui/tests/albums_and_info.rs) · [Account](crates/crangram-client/tests/transfers/channel_stories.rs) |
| Assign or move one boost | Tested | The review names the destination and any previous recipient. The client rechecks the selected slot and requires Telegram to confirm the new recipient. | [Review](crates/crangram-ui/tests/albums_and_info.rs) · [Transfer](crates/crangram-client/tests/transfers/channel_stories.rs) |
| Recover an interrupted boost request | Tested | An interrupted request needs a refresh and fresh approval. Stale confirmations have no effect. | [Client](crates/crangram-client/tests/transfers/channel_stories.rs) |
| Verify boost allocation with an eligible account | Eligibility | Check live assignment, cooldowns and the recipient’s updated boost count. | [Client](crates/crangram-client/tests/transfers/channel_stories.rs) |
| Check [giveaway participation](https://core.telegram.org/method/payments.getGiveawayInfo) | Tested | The original post offers Check status. Telegram can report participation or explain why an account cannot enter. | [Client](crates/crangram-client/tests/transfers/giveaway.rs) · [UI](crates/crangram-ui/tests/giveaway.rs) |
| Read a [giveaway result](https://core.telegram.org/constructor/payments.giveawayInfoResults) | Tested | The card shows an individual win or loss. A refund overrides a prize. A Stars prize shows the amount. | [Client](crates/crangram-client/tests/transfers/giveaway.rs) · [UI](crates/crangram-ui/tests/giveaway.rs) |
| Retry a giveaway check | Tested | A failed check offers Retry. A pending check blocks duplicates. Leaving the conversation clears the private result. | [Client](crates/crangram-client/tests/transfers/giveaway.rs) · [UI](crates/crangram-ui/tests/giveaway.rs) |
| Choose a [prepaid giveaway](https://core.telegram.org/api/giveaways) | Tested | Eligible channel and supergroup profiles list prepaid Premium and Stars prizes under Boost. Setup shows the winner count and prize. | [Client](crates/crangram-client/tests/transfers/channel_stories/prepaid.rs) · [Profile](crates/crangram-ui/tests/albums_and_info.rs) |
| Choose the giveaway audience and end time | Tested | The calendar uses local time. Telegram supplies the maximum period. The review shows the new member rule and winner visibility. | [Review](crates/crangram-ui/tests/albums_and_info.rs) · [Limit](crates/crangram-client/tests/transfers/channel_stories/prepaid.rs) |
| Require another public channel or group | Tested | Hosts can search their known public chats. Review identifies each required membership by name and username. The client rechecks the choices at launch. | [Client](crates/crangram-client/tests/transfers/channel_stories/prepaid.rs) · [Review](crates/crangram-ui/tests/albums_and_info.rs) |
| Restrict a giveaway to selected countries | Tested | The country picker uses [Telegram’s limit](https://core.telegram.org/api/config#giveaway-countries-max). The client rejects duplicate codes and unknown countries. An empty list permits all countries. | [Client](crates/crangram-client/tests/transfers/channel_stories/prepaid.rs) · [Review](crates/crangram-ui/tests/albums_and_info.rs) |
| Describe an extra prize | Tested | The host sees the additional prize before launch. A response with a different description cannot confirm a [Premium](https://core.telegram.org/constructor/inputStorePaymentPremiumGiveaway) or [Stars](https://core.telegram.org/constructor/inputStorePaymentStarsGiveaway) giveaway. | [Client](crates/crangram-client/tests/transfers/channel_stories/prepaid.rs) · [Review](crates/crangram-ui/tests/albums_and_info.rs) |
| Confirm a [prepaid launch](https://core.telegram.org/method/payments.launchPrepaidGiveaway) once | Tested | The client checks for a changed prize and requires a matching post in the intended chat. An unrelated reply cannot confirm publication. | [Client](crates/crangram-client/tests/transfers/channel_stories/prepaid.rs) |
| Verify a giveaway in an eligible channel | Eligibility | The [picker](crates/crangram-ui/src/channel_boost_dialog/giveaway/channels.rs) asks before adding a private channel or supergroup. The [client](crates/crangram-client/src/client/channel_boost/giveaway.rs) checks Telegram’s chat limit and rechecks access before launch. Premium winners can request a [gift review](crates/crangram-client/src/client/giveaway.rs) on the original post. The client rechecks the result before opening the gift. Redemption requires separate confirmation. Eligible hosts can review [Premium and Stars prices](crates/crangram-client/src/client/channel_boost/giveaway/shop.rs). CranGram rechecks the offer and eligibility before [provider checkout](crates/crangram-client/src/client/checkout/giveaway.rs). The [payment reminder](crates/crangram-client/src/storage/giveaway.rs) survives a restart. Reopening Premium or Stars prices shows an unresolved order before a new purchase. Hosts can clear the reminder after checking the provider. CranGram never resubmits the charge. Private access, payments, refunds and delivery to winners need live verification. | [Client](crates/crangram-client/tests/transfers/giveaway.rs) · [UI](crates/crangram-ui/tests/giveaway.rs) |
| Identify a sponsored channel post or bot banner | Tested | A swipe past the last channel post reveals the card. A bot banner sits above history. The card distinguishes recommendations and shows the sponsor and additional terms on request. | [Cards](crates/crangram-ui/tests/reporting/sponsored.rs) |
| Read spaced sponsored posts in a channel | Tested | The [server interval](https://core.telegram.org/constructor/messages.sponsoredMessages) counts ordinary posts. An album stays together. Loading older posts preserves existing positions. Each card has its own view and report actions. | [History](crates/crangram-ui/tests/reporting/sponsored.rs) · [Client](crates/crangram-client/tests/transfers/sponsored.rs) |
| Open a sponsored destination | Tested | Telegram links use the app router. External links open the browser chooser. The client caches each conversation’s offers for five minutes and ignores duplicate views. | [Chooser](crates/crangram-ui/tests/reporting/sponsored.rs) · [Client](crates/crangram-client/tests/transfers/sponsored.rs) |
| Report an eligible sponsored message | Tested | Telegram supplies the [report choices](https://core.telegram.org/api/sponsored-messages). The client rejects stale options and distinguishes a submitted report from hiding ads. An expired offer disappears. A Premium requirement leaves the card available. | [Report flow](crates/crangram-client/tests/transfers/sponsored.rs) · [Report controls](crates/crangram-ui/tests/reporting/sponsored.rs) |
| Recognize a promoted search result | Tested | [Sponsored peers](https://core.telegram.org/api/sponsored-messages) follow personal matches. The row shows a label and any disclosure supplied by the sponsor. A report removes the result. Regular matches keep their order. | [Search UI](crates/crangram-ui/tests/directory_search.rs) · [Client](crates/crangram-client/tests/transfers/global_search.rs) |
| Play a [video with a sponsored message](https://core.telegram.org/api/sponsored-messages#getting-sponsored-video-advertisements) | Tested | The fullscreen player requests offers for a channel video. Playback time excludes pauses and buffering. Seeking keeps the current schedule. | [Client](crates/crangram-client/tests/transfers/sponsored/video.rs) · [UI](crates/crangram-ui/tests/media_playback.rs) |
| Hide a video offer | Tested | Hide appears after the minimum display time. The player removes each offer at its maximum time. The next delay starts at dismissal. | [Client](crates/crangram-client/tests/transfers/sponsored/video.rs) · [UI](crates/crangram-ui/tests/media_playback.rs) |
| Verify sponsored delivery and placement | Eligibility | Check real impression accounting and channel spacing. Check rotation and picture-in-picture during video offers on a phone. | — |
| View channel [Star and TON revenue](https://core.telegram.org/method/payments.getStarsRevenueStats) | Tested | The owner can switch currencies in Statistics. The view shows lifetime earnings and current and available balances. Ownership changes hide the amounts. | [UI](crates/crangram-ui/tests/chat_stats.rs) · [Client](crates/crangram-client/tests/transfers/chat_stats.rs) |
| Verify creator revenue with Telegram | Eligibility | Check actual channel rights and payout status. The viewer cannot withdraw funds. | — |

</details>

### Business and automation

<details>
<summary>41 checks · E05 E08</summary>

[Business](https://core.telegram.org/api/business) · [Connected business bots](https://core.telegram.org/api/bots/connected-business-bots) · [Guest mode](https://core.telegram.org/api/bots/guest-mode) · [Managed bots](https://core.telegram.org/api/bots/managed-bots) · [Bot to bot](https://core.telegram.org/api/bots/bot-to-bot) · [AI](https://core.telegram.org/api/ai) · [Automation](https://telegram.org/blog/ai-bot-revolution-11-new-features)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Read a business address and open its map pin | Tested | A [published address](https://core.telegram.org/constructor/businessLocation) appears even without a valid pin. The map opens only after a tap. Invalid coordinates never reach the map handler. | [Client](crates/crangram-client/tests/transfers/extended_profile.rs) · [Map action](crates/crangram-ui/tests/extended_profile.rs) |
| Expand weekly business hours | Tested | The profile labels the business time zone and [open state at refresh](https://core.telegram.org/constructor/businessWorkHours). It respects the clock format, keeps breaks and splits overnight periods at midnight, including Sunday into Monday. | [Intervals](crates/crangram-client/tests/transfers/extended_profile.rs) · [Profile](crates/crangram-ui/tests/extended_profile.rs) |
| Switch to local business hours | Tested | Show my local time uses the current offsets from [Telegram](https://core.telegram.org/method/help.getTimezonesList) and the device. The original schedule stays visible if a lookup fails. The conversion applies current offsets to the whole week. | [Time zones](crates/crangram-client/tests/transfers/extended_profile.rs) · [Toggle](crates/crangram-ui/tests/extended_profile.rs) |
| Edit a [business address](https://core.telegram.org/method/account.updateBusinessLocation) | Tested | Owners can enter coordinates or request a location once. The form shows the public address and optional pin before publication. Removal requires confirmation. | [Client](crates/crangram-client/tests/transfers/extended_profile/business_address.rs) · [UI](crates/crangram-ui/tests/profile_media.rs) · [Location](crates/crangram-ui/tests/cranpose_services.rs) |
| Choose a business time zone | Tested | Settings lists [Telegram time zones](https://core.telegram.org/method/help.getTimezonesList). Search filters the list by identifier. The client rejects unlisted zones. | [Picker](crates/crangram-ui/tests/profile_media.rs) · [Client](crates/crangram-client/tests/transfers/extended_profile/business_hours.rs) |
| Review and publish weekly hours | Tested | The editor accepts split shifts and overnight periods. The review shows local times for all seven days. The client merges adjacent ranges across Sunday and checks the [28-period limit](https://core.telegram.org/api/business#opening-hours). Telegram must accept the change. | [Editor](crates/crangram-ui/tests/profile_media.rs) · [Requests](crates/crangram-client/tests/transfers/extended_profile/business_hours.rs) |
| Remove opening hours | Tested | Removal needs a separate confirmation. The client rejects a stale edit or an active away rule that uses opening hours. | [Confirmation](crates/crangram-ui/tests/profile_media.rs) · [Removal](crates/crangram-client/tests/transfers/extended_profile/business_hours.rs) |
| Show business hours and address | Eligibility | Check publication from a second account, daylight saving transitions and the system map app. | — |
| Create a quick reply or append text | Tested | Settings checks the [shortcut name and limits](https://core.telegram.org/method/messages.checkQuickReplyShortcut) before editing. The owner can add formatted text to a new or existing shortcut. Saving preserves the current draft. | [Settings](crates/crangram-ui/tests/profile_media.rs) · [Client](crates/crangram-client/tests/transfers/quick_replies.rs) |
| Attach a file to a quick reply | Tested | The editor shows the file name before reading its contents. Save adds an original document with an optional formatted caption to the account’s [shortcut](https://core.telegram.org/api/business#quick-reply-shortcuts). It preserves the open chat draft. | [Picker](crates/crangram-ui/tests/profile_media/quick_file.rs) · [Upload](crates/crangram-client/tests/transfers/quick_replies/files.rs) |
| Remove one message from a shortcut | Tested | A separate confirmation removes one reviewed text or attachment from a multi-message shortcut. A single-message shortcut keeps the existing Delete shortcut action. | [Confirmation](crates/crangram-ui/tests/profile_media/quick_file.rs) · [Client](crates/crangram-client/tests/transfers/quick_replies/files.rs) |
| Review and send a quick reply | Tested | The attachment menu in a private chat lists [shortcuts](https://core.telegram.org/api/business#quick-reply-shortcuts). Review shows the text and media labels. Send uses the reviewed IDs. A remote change invalidates the selection. | [Picker](crates/crangram-ui/tests/effects_dice_emoji.rs) · [Client](crates/crangram-client/tests/transfers/quick_replies.rs) |
| Rename a quick reply | Tested | The [name editor](https://core.telegram.org/method/messages.editQuickReplyShortcut) starts with the current command. The owner cannot reuse another shortcut name. | [Settings](crates/crangram-ui/tests/profile_media.rs) · [Client](crates/crangram-client/tests/transfers/quick_replies.rs) |
| Reorder quick replies | Tested | Move up and Move down submit the [full shortcut order](https://core.telegram.org/method/messages.reorderQuickReplies). The order of messages inside a shortcut stays intact. | [Settings](crates/crangram-ui/tests/profile_media.rs) · [Client](crates/crangram-client/tests/transfers/quick_replies.rs) |
| Delete a quick reply | Tested | The owner reviews the messages before [deleting a shortcut](https://core.telegram.org/method/messages.deleteQuickReplyShortcut). A second tap confirms the action. A stale review blocks deletion. | [Settings](crates/crangram-ui/tests/profile_media.rs) · [Client](crates/crangram-client/tests/transfers/quick_replies.rs) |
| Verify shortcut delivery and management | Eligibility | Check multi-message delivery and the order across accounts and devices. Verify real document delivery and cancellation from the system picker. | — |
| Configure or disable [greetings](https://core.telegram.org/constructor/inputBusinessGreetingMessage) | Tested | Settings offers a saved quick reply and the four inactivity intervals. Disabling a greeting requires confirmation. | [Settings](crates/crangram-ui/tests/profile_media.rs) · [Client](crates/crangram-client/tests/transfers/quick_replies/automatic.rs) |
| Select [automatic reply recipients](https://core.telegram.org/constructor/inputBusinessRecipients) | Tested | Choose categories or private chats. All except inverts the selection. The client refuses to drop unresolved recipients. | [Client](crates/crangram-client/tests/transfers/quick_replies/automatic.rs) |
| Schedule an [away reply](https://core.telegram.org/constructor/inputBusinessAwayMessage) | Partial | Choose Always, outside published hours or a custom period. The [editor](crates/crangram-ui/src/presentation/business_reply_editor.rs) keeps custom dates when you switch schedules. Greeting and Away keep separate drafts while the page is open. The new draft behavior has source checks only. The client validates the end time and sends the offline setting. | [Settings](crates/crangram-ui/tests/profile_media.rs) · [Client](crates/crangram-client/tests/transfers/quick_replies/automatic.rs) |
| Verify greeting and away delivery | Eligibility | Check live recipient filtering and schedule boundaries on a Business account. | — |
| Open a business chat link | Tested | Both [link formats](https://core.telegram.org/api/links#business-chat-links) show the recipient and suggested message. Add to draft keeps earlier text. The sender can edit the message before sending. Closing a preview cancels late results. | [Client](crates/crangram-client/tests/transfers/deep_link_preview.rs) · [UI](crates/crangram-ui/tests/deep_link_preview.rs) |
| See business links and their view counts | Tested | Settings loads the owner's [link list](https://core.telegram.org/method/account.getBusinessChatLinks) on request. The list shows the private label and the address. Copy link uses the returned URL. Reading the list never resolves a link. | [Settings](crates/crangram-ui/tests/profile_media.rs) · [Client](crates/crangram-client/tests/transfers/business_links.rs) |
| Create a business chat link | Tested | The owner can choose a private label and formatted message. A single submission waits for the [server URL](https://core.telegram.org/method/account.createBusinessChatLink). After an uncertain response the owner must refresh before retrying. | [Form](crates/crangram-ui/tests/profile_media.rs) · [Client](crates/crangram-client/tests/transfers/business_links.rs) |
| Edit a business chat link | Tested | The form starts with the existing label and suggested message. The client checks the [updated address](https://core.telegram.org/method/account.editBusinessChatLink) before replacing the row. | [Editor](crates/crangram-ui/tests/profile_media.rs) · [Client](crates/crangram-client/tests/transfers/business_links.rs) |
| Delete a business chat link | Tested | The owner can cancel or confirm. A stale selection cannot revoke a changed link. The row stays until [Telegram confirms](https://core.telegram.org/method/account.deleteBusinessChatLink) deletion. | [Confirmation](crates/crangram-ui/tests/profile_media.rs) · [Client](crates/crangram-client/tests/transfers/business_links.rs) |
| Verify business chat links on Telegram | Eligibility | Check account access, the live view counter and the suggested message on a recipient account. Check the old URL after revocation. | — |
| Inspect a [connected business bot](https://core.telegram.org/method/account.getConnectedBots) | Tested | Settings shows the bot’s name and granted [permissions](https://core.telegram.org/constructor/businessBotRights). The recipient summary distinguishes selected chats from excluded chats. | [Client](crates/crangram-client/tests/transfers/business_bots.rs) · [Settings](crates/crangram-ui/tests/profile_media.rs) |
| Disconnect a [business bot](https://core.telegram.org/method/account.updateConnectedBot) | Tested | Cancel keeps the connection. Confirmation applies only to the reviewed list. The client loads the list again after an update. A failed disconnect requires a refresh. | [Client](crates/crangram-client/tests/transfers/business_bots.rs) · [Settings](crates/crangram-ui/tests/profile_media.rs) |
| [Pause or resume bot access](https://core.telegram.org/method/account.toggleConnectedBotPaused) in one chat | Tested | The private profile shows the managing bot and its reply permission. Pause affects this chat. Resume requires confirmation. An uncertain result calls for a fresh profile. | [Client](crates/crangram-client/tests/transfers/extended_profile/bot_chat.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| [Exclude a private chat](https://core.telegram.org/method/account.disablePeerConnectedBot) | Tested | Confirmation explains why the owner must reconnect the bot to restore access. A refreshed profile invalidates an earlier decision. Exclusion leaves the account connection intact. | [Client](crates/crangram-client/tests/transfers/extended_profile/bot_chat.rs) · [UI](crates/crangram-ui/tests/extended_profile.rs) |
| Find an [eligible business bot](https://core.telegram.org/api/bots/connected-business-bots) | Tested | Settings checks a username only when no bot is connected. Looking up a bot grants no access. A refresh invalidates an old result. | [Client](crates/crangram-client/tests/transfers/business_bots.rs) · [UI](crates/crangram-ui/tests/profile_media.rs) |
| [Connect a bot](https://core.telegram.org/method/account.updateConnectedBot) to selected chats | Tested | The owner selects private chats or exclusions and reviews the exact permissions. The form starts empty. Cancel returns to the editor. Duplicate confirmations cannot submit twice. | [Client](crates/crangram-client/tests/transfers/business_bots.rs) · [UI](crates/crangram-ui/tests/profile_media.rs) |
| Edit an existing bot connection | Tested | Edit access starts with the current chat filters and [permissions](https://core.telegram.org/method/account.updateConnectedBot). The owner can change them without disconnecting the bot. Cancel leaves access unchanged. A refreshed list dismisses an old review. | [UI](crates/crangram-ui/tests/profile_media.rs) |
| Preserve a bot’s excluded chats | Tested | The editor shows Telegram’s [permanent exclusions](https://core.telegram.org/constructor/inputBusinessBotRecipients). Updates retain them. A missing recipient blocks the update. The client reloads the server list after a successful change. | [Client](crates/crangram-client/tests/transfers/business_bots.rs) |
| Verify business bot access on Telegram | Eligibility | Check delivery in selected and excluded chats, paused access and revocation on an eligible account. Verify permission changes across sessions. | — |
| Mention a guest bot in a conversation | Tested | Decodes `user.bot_guestchat` and `message.guestchat_via_from`, displays composer message-scope notice (`guest-bot-scope-banner`) and bubble reply attribution (`guest-bot-reply-badge-*`) in `bot_management.rs` + `message_view.rs`. | [Client](crates/crangram-client/tests/transfers/parity_wave3c.rs) · [UI](crates/crangram-ui/tests/parity_wave3c.rs) |
| Allow communication between bots | Tested | Layer 237 `bots.setBotSettings` (`bot_to_bot_communication_mode`) toggle with explicit shared-chat exchange visibility notice in `bot_management.rs` + `bot_management_dialog.rs`. | [Client](crates/crangram-client/tests/transfers/parity_wave3c.rs) · [UI](crates/crangram-ui/tests/parity_wave3c.rs) |
| Create or manage a delegated bot | Tested | Layer 237 `bots.getAdminedBots`, `bots.createBot`, `bots.setBotInfo`, and `bots.exportBotToken` (masked by default, explicit reveal and revoke/rotate) in `bot_management.rs` + `bot_management_dialog.rs`. | [Client](crates/crangram-client/tests/transfers/parity_wave3c.rs) · [UI](crates/crangram-ui/tests/parity_wave3c.rs) |
| Assign an automated group moderator | Tested | Decodes `channelFull.guard_bot_id`, configures Layer 237 `channels.toggleJoinRequest` (`guard_bot` + invite policy), and links directly to the Admin Action Log in `group_moderation_extras.rs` + `bot_management.rs`. | [Client](crates/crangram-client/tests/transfers/parity_wave3c.rs) · [UI](crates/crangram-ui/tests/parity_wave3c.rs) |
| Use AI editing on selected text | Tested | Layer 237 `messages.composeMessageWithAI` with Rewrite/Proofread/Emojify/Translate modes, style/tone selection, sequence-guarded cancellation preserving original text, and Apply to Draft in `ai_assist.rs` + `ai_assist_dialog.rs`. | [Client](crates/crangram-client/tests/transfers/parity_wave3c.rs) · [UI](crates/crangram-ui/tests/parity_wave3c.rs) |
| Summarize a post or article | Tested | Layer 237 `messages.summarizeText` from channel posts and Instant View articles with explicit remote-processing disclosure, server availability fallback, and Summary/Original toggle preserving full original text in `ai_assist.rs` + `ai_assist_dialog.rs`. | [Client](crates/crangram-client/tests/transfers/parity_wave3c.rs) · [UI](crates/crangram-ui/tests/parity_wave3c.rs) |

</details>

### Identity and regional services

<details>
<summary>6 checks · E07 E09</summary>

[Passport](https://core.telegram.org/api/passport) · [Age verification](https://core.telegram.org/api/age-verification) · [Fragment](https://core.telegram.org/api/fragment) · [Verification](https://core.telegram.org/api/bots/verification) · [Login links](https://core.telegram.org/api/url-authorization)

| Action or check | CranGram | Current behavior or next check | Evidence |
| --- | --- | --- | --- |
| Share identity documents through Passport | Tested | Implements pure-Rust Telegram Passport crypto (`PBKDF2-HMAC-SHA512`, `AES-256-CBC`, `SHA-256`/`SHA-512`, PEM `RSA-OAEP-SHA1`), encrypted document vault (`account.getAllSecureValues`, `saveSecureValue`, `deleteSecureValue`), `tg://passport` link routing, and third-party bot request review (`account.getAuthorizationForm`, `acceptAuthorization`). | [Crypto](crates/crangram-crypto/tests/passport.rs) · [Client](crates/crangram-client/tests/transfers/passport.rs) · [UI](crates/crangram-ui/tests/passport.rs) |
| Complete an age check | Eligibility | Settings asks Telegram for the [regional requirement](https://core.telegram.org/api/age-verification). The user can cancel or open the designated Mini App. The client rechecks server policy after the event. A tap on a restricted post checks current policy and requests only that post. The same [access rules](https://core.telegram.org/api/age-verification) apply to restricted profiles and channel histories. Regional device checks remain open. | [Client](crates/crangram-client/src/client/age_check.rs) · [Consent](crates/crangram-ui/src/mini_apps_ui.rs) |
| Review a third-party verification badge | Eligibility | Check the issuer and the explanation before trusting a badge. | — |
| Use a collectible public address | Eligibility | Check entitlement before changing an assigned handle. | — |
| Open a regional wallet integration | Eligibility | Availability depends on the provider and region. The Mini App guard rejects unsupported wallet targets. | [Client](crates/crangram-client/tests/transfers/mini_apps.rs) |
| Distinguish a wallet decision from a Mini App response | Tested | The conversation summary hides the session identifier and Mini App payload. | [Client](crates/crangram-client/tests/media_playback.rs) |

</details>

## Platforms & Releases

[v0.1.44](https://github.com/samoylenkodmitry/crangram/releases/tag/v0.1.44) publishes nine packages from [c9032f1f](https://github.com/samoylenkodmitry/crangram/commit/c9032f1f). The [Samsung upgrade](https://github.com/samoylenkodmitry/crangram/issues/52#issuecomment-8291164815) checked the ARM64 APK digest and signing certificate. The signed-in account survived a cold launch. The [changes after v0.1.44](https://github.com/samoylenkodmitry/crangram/compare/v0.1.44...main) need a newer build.

[GitHub Releases](https://github.com/samoylenkodmitry/crangram/releases) lists the files that have finished uploading for each tag. The [release workflow](.github/workflows/release.yml) builds the following packages. [Issue #52](https://github.com/samoylenkodmitry/crangram/issues/52) records package verification and outstanding device checks.

| Target | Package |
| --- | --- |
| macOS arm64 | Developer ID signed and notarized app in a tar archive |
| Linux x86_64 | Desktop tar archive |
| Windows x86_64 | Desktop ZIP archive |
| Android | Signed APKs for arm64-v8a, armeabi-v7a, x86_64 and x86 |
| iOS | Unsigned device IPA and a separate simulator app ZIP. Device installation requires signing. |
| CranOS | [CranOS](https://github.com/samoylenkodmitry/cranos) embeds the client with `--no-default-features`. |

The Windows ZIP supports optional Telegram link handling from the next build that includes [Cranpose #4165](https://github.com/samoylenkodmitry/Cranpose/pull/4165). The first launch from the extracted folder registers CranGram as a candidate for `tg` in [Windows Default Apps](https://learn.microsoft.com/en-us/windows/win32/shell/default-programs). Windows keeps the existing choice until you select CranGram. A launch from a new folder updates the executable path. Windows activation still needs a device check.

Linux users can register CranGram as a Telegram link handler. The desktop session must have the extracted executable on its PATH. The desktop entry accepts one Telegram URL. The desktop decides which app handles the link.

~~~sh
install -Dm755 crangram "$HOME/.local/bin/crangram"
install -Dm644 dev.cranpose.crangram.png "$HOME/.local/share/icons/hicolor/512x512/apps/dev.cranpose.crangram.png"
install -Dm644 dev.cranpose.crangram.desktop "$HOME/.local/share/applications/dev.cranpose.crangram.desktop"
update-desktop-database "$HOME/.local/share/applications"
~~~

## Tooling

The source checks inspect locked manifests, formatting and architecture rules. They skip builds and tests. The inventory command lists direct API references and unmatched methods.

```sh
just precommit
python3 scripts/telegram_methods.py --details
```

The development build command targets one app artifact and stops after one minute. It uses Cargo's existing cache. Desktop and iOS link the Rust library. Android packages the shared library. The app skips the unused static archive. A cold build can exceed that limit. Agents should use the installed app when possible. `just build` targets the desktop binary. `just build android` targets the ARM64 shared library with a configured Android toolchain.

The [iOS launch test](platform/ios/tests/CranGramLaunchTests.swift) opens a simulator build on a new device. It checks the sign-in screen after a cold start and after a return from the Home Screen. It uses the XCTest runner from the pinned Cranpose checkout. It requires Xcode with an installed iOS simulator runtime.

```sh
platform/ios/build-app.sh aarch64-apple-ios-sim
python3 -B platform/ios/test-launch.py target/aarch64-apple-ios-sim/debug/CranGram.app
```

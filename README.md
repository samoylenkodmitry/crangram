# CranGram

Pure-Rust Telegram client built from scratch on [Cranpose](https://github.com/samoylenkodmitry/Cranpose) for Linux, macOS, Windows, iOS, Android and CranOS.

## Features

- **Pure Rust, zero `unsafe`, zero C/FFI** — no TDLib, OpenSSL, `ring`, SQLite, or `libopus`.
- **Zero platform `#[cfg]` crutches in app code** — sockets, clock, entropy, blob storage, push tokens, notifications, audio input/output, and file/image pickers all come from Cranpose's unified services.
- **Full protocol stack in one phase**:
  - `crangram-tl`: build-time TL parser & codegen from official Layer 237 `api.tl`, `mtproto.tl`, and `end_to_end.md`.
  - `crangram-crypto`: AES-256-IGE/CTR, RSA-2048 pad/encrypt, Pollard's rho PQ factorization, DH 2048 safe-prime checks, MTProto 2.0 / E2E / VoIP KDFs, SRP-6a 2FA, identicon & 333-emoji fingerprints, encrypted file crypto.
  - `crangram-mtproto`: sans-I/O MTProto 2.0 engine (Obfuscated2, abridged/intermediate/padded transports, auth key exchange, session/salt management, RPC multiplexing, multi-DC pool).
  - `crangram-secret`: Telegram Secret Chats (E2E DH handshake, layer negotiation, seq tracking, PFS rekeying, TTL timers, encrypted media).
  - `crangram-voip`: Telegram VoIP (signaling state machine, DH + 4-emoji fingerprint, reflector/P2P UDP packet engine, jitter buffer, AEC/NS/AGC, pure-Rust Opus via `opus-pure`).
  - `crangram-client`: cooperative async client over `cranpose-services`.
  - `crangram-ui`: responsive Cranpose UI (adaptive split view on desktop/CranOS/tablet, stack navigation on mobile).

## Scheduled messages

The attachment menu in a cloud chat offers **Pick date** and time shortcuts for text messages. The picker shows UTC. **When online** appears for an offline user with a visible last-seen time. The send button submits the message to Telegram. CranGram keeps the draft until Telegram confirms delivery or scheduling.

**Scheduled** opens the current chat’s queue. It includes messages scheduled on other devices. Each entry offers **Reschedule**. **Send now** and **Delete** ask for confirmation. Secret chats have no server queue.

## Tooling

```sh
just fmt-check
just ast-grep
just clippy
just check-targets
```

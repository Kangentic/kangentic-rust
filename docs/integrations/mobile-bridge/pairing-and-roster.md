---
type: Reference
title: Pairing and device roster
description: "How a phone pairs: the QR payload, single-use token and derived relay slot, the token-bound Noise PSK chosen over SPAKE2, SAS comparison and the pairing-confirm frame, the Ed25519-signed device roster, drop-plus-rekey revocation, and the permission levels a phone keeps across launches."
tags: [mobile, pairing, roster, noise]
sources:
  - resource: crates/protocol/src/capabilities/levels.rs
  - resource: crates/main/mobile-bridge/bridge/src/dev_quick_pair.rs
  - resource: crates/renderer/components/settings/tabs/src/mobile_devices_tab.rs
  - resource: crates/renderer/components/settings/tabs/src/mobile_devices_tab/edit_phone_dialog.rs
  - resource: crates/main/mobile-bridge/relay/src/pairing/service.rs
  - resource: crates/main/mobile-bridge/relay/src/pairing/token.rs
  - resource: crates/main/mobile-bridge/bridge/src/roster_store.rs
  - resource: crates/main/mobile-bridge/bridge/src/service.rs
  - resource: crates/protocol/src/crypto/handshake.rs
  - resource: crates/protocol/src/crypto/sas.rs
  - resource: crates/protocol/src/crypto/slot.rs
  - resource: crates/protocol/src/pairing/confirm.rs
  - resource: crates/protocol/src/pairing/qr.rs
  - resource: crates/protocol/src/roster.rs
  - resource: crates/protocol/src/roster/fingerprint.rs
  - resource: crates/main/mobile-bridge/bridge/src/identity.rs
---
# Pairing and device roster

## Pairing Ceremony

Direction: **the desktop displays a QR code, the phone scans it.** The desktop is the trust root.

1. The user clicks "Pair a device" in the Mobile Devices settings tab. This mints a single-use pairing token (32 random bytes, 10 minute lifetime, `crates/main/mobile-bridge/relay/src/pairing/token.rs`) and opens a relay connection on a slot **derived from** the token (`crates/protocol/src/crypto/slot.rs`) (a labeled BLAKE2s hash, 16 bytes). The slot is deliberately not the token itself: it travels in cleartext in the relay URL's query string, while the same token is the Noise PSK, so dialing it verbatim would publish the PSK to every hop that can read a request URI. The token itself never leaves the QR code.
2. The QR payload (encoded as a `kangentic-pair://...` URI by `crates/protocol/src/pairing/qr.rs`) carries: the desktop's static X25519 public key, the pairing token, the relay address, an expiry timestamp, and the protocol version. It is a pairing *bootstrap*, not a long-lived secret.
3. The phone scans the QR and runs the initiator side of a **Noise_IKpsk0_25519_ChaChaPoly_BLAKE2s** handshake (`crates/protocol/src/crypto/handshake.rs`), with the pairing token mixed in as the Noise PSK.

### Design decision: token-bound Noise PSK instead of SPAKE2

The original research doc considered a PAKE (SPAKE2) for the pairing exchange so two devices could authenticate from a short, human-typed code. What actually shipped uses a **high-entropy, machine-generated token as a Noise PSK** instead. The reasoning: a PAKE's real value is defending a *low-entropy, human-typed* code against offline dictionary attacks. A 32-byte token scanned from a QR is already high-entropy, so an online-guess-only, single-use property (the same property a PAKE would give a short code) falls out of the token itself - no PAKE is needed to get it. Avoiding SPAKE2 also sidesteps a real practical gap: there is no maintained, audited JavaScript SPAKE2 implementation (the one npm package is years-stale, draft-08, and Node-only, which the React Native phone app cannot run). Using PSK-mode Noise instead keeps exactly **one** audited crypto primitive (Noise) across both pairing and ongoing sessions, rather than two.

### SAS confirmation and the pairing-confirm frame

After the handshake completes, both sides derive a **Short Authentication String** (`crates/protocol/src/crypto/sas.rs`) from the handshake transcript hash - a 6-digit code, Matrix-style commitment-before-reveal (the derivation also yields an emoji sequence, unused since neither side renders it: the digits alone already carry the full comparison, and emoji added cross-platform font risk with no assurance). The phone shows its code with a single **Confirm** button; the desktop shows the same code under "Waiting for your phone…" and does not ask a second question - the human already answered it once, on the phone. Backing out on the phone (not the code prompt) is the rejection: there is no separate reject frame.

Tapping Confirm sends a **pairing-confirm frame** (`crates/protocol/src/pairing/confirm.rs`) - a fixed plaintext constant, AEAD-sealed under the cipher state the just-completed IKpsk0 handshake already produced. This is a **liveness and intent signal, not the pairing's security boundary**: a relay-in-the-middle already holds a valid session with the desktop and could forge any frame it wants. The actual defense is unchanged - the SAS comparison the human makes before tapping Confirm. What the frame buys instead: both peers derive their transport keys from the SAME completed handshake transcript, so if the sealed frame opens under the desktop's key, the two transcripts necessarily agree, which means the SAS the human compared necessarily agreed too. **The AEAD open IS the desktop's SAS verification** - that is why the frame carries no digits of its own.

On a successful open, the desktop auto-enrolls: it signs the phone's static public key (never any key carried in a payload - the pairing service always reads the key the handshake proved) into the device roster, using the phone-supplied device name from the handshake's message-1 payload and the full capability grant (see [Capability Verbs](capability-verbs.md#capability-verbs-1)). The desktop only interrupts the human on **timeout** (`waiting-for-phone` bounded by whatever is left of the pairing token's 10-minute TTL, `sas-pending` a flat 5-minute window, generous because a human is physically tapping their phone). A confirm frame that fails to open is **ignored**, not surfaced as a mismatch: the frame is unauthenticated and the relay slot is reachable by anyone who can read the request URI, so ending the ceremony on the first bad one handed any such observer a way to abort a pairing at will. Ignoring is safe because the cipher advances its nonce only on a successful decrypt, so the real frame still opens afterward. A device's name and permissions can be changed afterward from its tile in the paired-devices list; neither is part of the ceremony.

## The desktop's identity

The desktop's keys are in `mobile-bridge-identity.json` in the config folder, encrypted through the operating system's secret store. Without real encryption (on Linux, the built-in fallback key does not count) the app refuses to create them. An identity file that cannot be read is moved aside under a dated name before a new identity is made. 0.74.0 loaded a stored key of the wrong length. The app does not: it makes new keys, and every phone must pair again.

## Signed Device Roster

`crates/main/mobile-bridge/bridge/src/roster_store.rs` persists the device roster (one JSON file, globally scoped - like the identity, this represents the desktop installation, not any one project). Every entry (device id, static public key, display name, capabilities, paired-at, expiry, signature) is signed with the desktop's Ed25519 master signing key at pairing time and **re-verified against that same key every time the roster is loaded from disk**. A corrupted or hand-edited roster file degrades to "that device drops out," not "an unverified entry is silently trusted" - the roster, not the relay, is the source of truth for who is paired.

The paired-devices list identifies each device by a **key fingerprint** (`crates/protocol/src/roster/fingerprint.rs`): the leading 16 hex characters of its static public key, in four space-separated groups. That is the identity the ceremony actually bound and the SAS actually confirmed, unlike a display name (not unique, and user-editable) or a hardware id (unavailable on modern Android, and permanent PII). The mobile app formats it identically, so a user can hold the phone next to the desktop and compare the two directly - hence front-only slice, no ellipsis, no case change.

### Revocation is drop-plus-rekey

Revoking a device removes its entry from the roster **and** is intended to rotate the desktop's own static identity key. Dropping the roster entry alone is not sufficient: Noise KK's mutual authentication only proves possession of a static keypair, so a revoked device that already completed a handshake could still authenticate against a future session as long as the desktop's static key is unchanged. Phases 1 and 2 ship the roster-side "drop" half (`roster_store.rs`) plus teardown of that device's live session and subscriptions; a full key-rotation-and-re-provisioning flow for any *other* still-paired devices is Phase 3 scope, since a small paired-device count is the common case in practice.

Revocation is also **announced**: before the drop, a revoke sends a goodbye tagged `Final` over the established session (a no-op when the session is not established or its transport is down), so a connected phone clears its own pairing - trust anchor, push key, cached desktop content - immediately instead of showing "Connecting" forever against a slot the desktop will never dial again. The same signal works in reverse: when the phone's own unpair Final arrives, the desktop drops the device outright (roster, push registration, session) rather than merely marking it offline, with no goodbye echoed back. A Final is only ever sent on deliberate unpair - never on quit, disable, shutdown, backgrounding, or reconnect - which is exactly what lets both sides act on it as revocation.

### Permission levels

A new phone gets **Full control**: the pairing grants every verb and writes the entry at level `full`. The phone is an extension of the user's own desktop, not a third-party integration. The same person holds both devices, and the QR scan plus SAS comparison (the pairing-confirm frame, see [SAS confirmation](#sas-confirmation-and-the-pairing-confirm-frame)) already prove they hold both, so pairing asks nothing more. The protocol still defines no shell, file, or arbitrary-command verb, and **unpair remains the kill switch**.

Settings > Mobile Devices then narrows a phone to one of three levels (`MobileAccessLevel`). The level rules live in `crates/protocol/src/capabilities/levels.rs`, and `@kangentic/protocol` has the same rules so the phone names its own grant the same way:

- **View only** is exactly these verbs: `read-stream`, `read-board`, `read-diff`, `board-tool-read` and `register-push`. Notifications are in it, since a push is how a watching phone learns an agent needs it.
- **Full control** is every verb, including the ones later updates add.
- **Custom** is any other set, chosen switch by switch in the Edit phone dialog. The Control group holds the other nine verbs.

The settings tab sends only the verb set. The core derives the level from it: an exact preset set is that preset, and anything else is Custom.

**Where the level lives.** The roster file sits in the shared config directory, so a dev build, the installed release and an older preview all read it. Adding the level to the entry's signed encoding would fail every entry in an older build, which would drop the phone and save the filtered roster, unpairing it for good. So the level sits beside the entry instead: `accessLevel`, `addedBy` (`dev-rig` for the dev rig's phone) and `accessSignatureHex`, the master key's signature over the device id, static key, level and mark under the domain `kangentic-roster-access-v1`. An older build ignores the fields and its next write drops them. The phone stays paired and reads as Full again, which is what it was before levels. An entry with no access fields reads as Full, and one whose access signature fails reads as Custom, so a tampered level never widens at launch. One gap stays open: a local process that strips the three fields turns a narrowed phone back into Full. It still cannot add a device, which is what the roster signature exists to stop.

**The launch grant follows the level.** Every app launch grants new verbs once, after the identity and roster are read and before any session opens. A Full phone gets any verb it lacks, a View only phone gets exactly the View set, and a Custom phone gets nothing. Custom gets nothing because nobody chose the new verb for it. The write takes the same path as a change in Settings, and happens only when the set differs, so the entry is re-signed rather than invalidated (capabilities are inside the Ed25519-signed payload; see [Signed Device Roster](#signed-device-roster)).

**Narrowing takes effect at once.** When a change removes verbs from a connected phone, it swaps the session's grant and closes the subscriptions those verbs opened, by key prefix (`read-stream` `stream:`, `read-board` `board:`, `read-diff` `diff:`, `interactive-terminal` `terminal-size:`). Losing `register-push` removes the phone's push registration even when no session is open, since the push notifier never checks the grant. Each board the phone was watching before the close then gets a `grant-changed` board event, so the phone re-reads the snapshot and its `grantedCapabilities` (see [Data Feeds](data-feeds.md)). A phone that lost `read-board` hears it too, and its re-read meets the refusal instead of a frozen board. A phone watching no board at all (it lost `read-board` earlier) is told on every project instead, so getting Boards back reaches it without a reconnect. A feed request already past its grant check when the narrowing lands opens its subscription after the close, so the desktop checks the grant again once the handler returns, closes that feed, and answers with the refusal. Every refusal of a verb the grant leaves out carries `code: 'not-granted'`, so the phone drops the verb from its copy of the grant and shows nothing.

**The dev rig's phone.** In a dev build of 0.74.0, the dev quick pair adds the mobile dev rig's phone at Full control as "Dev phone" with the dev-rig mark, which the tile shows as a Dev badge. A phone already in the roster keeps its level, grant and name on every later rig run. An entry from before the mark gets the mark, and only the rig's old default name, "Dev Quick Pair", becomes "Dev phone". The app does not start the dev quick pair yet.

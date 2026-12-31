---
type: Reference
title: Mobile bridge overview
description: "The mobile bridge's local relay mode and dev quick pair, where the desktop side and the shared protocol crate live, how the app wires them up, and how protocol changes stay wire-compatible with the phone app and the relay."
tags: [mobile, bridge, protocol, layout]
sources:
  - resource: crates/main/mobile-bridge/
  - resource: crates/protocol/src/
  - resource: crates/shared/domain/src/mobile_bridge.rs
    title: resolve_relay_mode, resolve_relay_url
  - resource: crates/main/core/src/remote/phones.rs
---
# Mobile bridge overview

Kangentic's mobile companion app (`kangentic-mobile`, a separate repo) pairs with the desktop over an end-to-end encrypted connection so a user can walk away from their PC while agents run, then get notified, read the live conversation, see code changes, send messages back, and move tasks from their phone. The full product rationale and architecture research live in [docs/research/mobile-companion-app.md](../../research/mobile-companion-app.md); this doc covers what actually shipped in the desktop bridge and the shared protocol.

This doc covers **Phase 1 (protocol, pairing & secure relay transport)**, **Phase 2 (data feeds, interactive control & capabilities)**, and the shipped core of **Phase 3 (session lifecycle honesty & E2E push notifications)**: identity, pairing ceremony, signed device roster, capability-verb envelope, ongoing session crypto, outbound relay transport client, the live capability-verb handlers, the data feeds they subscribe to (SessionManager output, the transcript service, board state, git diffs), and the E2E-encrypted push pipeline, which sends nothing yet ([Push notifications](push-notifications.md)). See [Scope](scope.md) for what is still deferred to later phases.

## Build gating

Every build has the bridge: the Mobile Devices settings tab, its `mobileBridge.*` settings, and the start of a persisted `mobileBridge.enabled`. `mobileBridge.enabled` defaults to `false`, so the bridge is off until the user turns it on.

Two things are for development only:

- **The dev quick pair** (`crates/main/mobile-bridge/bridge/src/dev_quick_pair.rs`). It mirrors a small handshake through the repo's gitignored `.kangentic/mobile-dev-pairing/` folder and adds the mobile dev rig's phone to the signed roster at Full control, named "Dev phone" with the dev-rig mark, with no QR code or code comparison (see [Permission levels](pairing-and-roster.md#permission-levels)). The app does not start the dev quick pair yet.
- **The `'local'` relay mode**, `ws://127.0.0.1:8080`, for a relay running on the same computer. Only a dev build offers it. `resolve_relay_mode()` (`crates/shared/domain/src/mobile_bridge.rs`) also reads a stored `local` as hosted outside a dev build, because `mobileBridge.*` is global config that a dev build and a release can share. `resolve_relay_url()` and the settings control both go through that one function, so the mode on screen always matches the address dialed. A custom address that does not validate falls back to the hosted relay.

## Layout

```
crates/protocol/src/            # wire format and encryption
  crypto/                       # keys, the Noise handshakes, SAS, relay slot ids, secretstream, push envelopes
  wire/                         # message envelope, framing and size caps, handshake-or-application tag
  pairing/                      # the QR payload, the pairing-confirm frame, relay address rules
  roster/                       # signed roster entries, key fingerprints
  capabilities/                 # the verbs, permission levels, board tool names, the task report
  events/                       # the events a phone receives
  transport.rs                  # the Transport trait
  version.rs                    # PROTOCOL_VERSION and the handshake prologue

crates/main/mobile-bridge/bridge/src/   # the desktop's link to paired phones
  service.rs, service/          # identity, roster, pairing, sessions, push
  identity.rs, roster_store.rs  # the desktop's keys and the signed device list
  session/                      # one phone's encrypted session and its subscriptions
  capability_router.rs          # deny-by-default verb dispatch
  handlers/                     # one module per verb, plus the board tool allowlist and wire mapping
  board_event_bus.rs, session_lifecycle_feed.rs, spawn_progress_feed.rs, queue_place_feed.rs

crates/main/mobile-bridge/relay/src/
  pairing/                      # the pairing token and ceremony
  transport/                    # the relay WebSocket client, reconnect, proxy
  push/                         # registrations, triggers, clears, Expo
  uploads/                      # files a phone sends
```

The core builds the link in `crates/main/core/src/remote/phones.rs` and attaches it after the board is loaded. A quit disposes of it before it ends the terminals (see [Synchronous Shutdown](../../../.claude/rules/synchronous-shutdown.md)). The window talks to it through the `MOBILE_*` messages in `crates/shared/types/src/ipc.rs` (see [Mobile Bridge](../../architecture/ipc/app-channels.md#mobile-bridge-14-channels)). `crates/main/ipc/task-handlers/src/mobile_bridge.rs` handles them, and `crates/renderer/components/settings/tabs/src/mobile_devices_tab.rs` is the settings tab.

## Why a separate package

The wire format, the Noise handshakes and the verb list are in one crate, `crates/protocol`, apart from the bridge that uses them.

The crate is the source of the protocol. The phone app uses the npm package `@kangentic/protocol`, which follows the crate, and the relay uses that package in its tests only. The app does not build or publish it. What the app and the package send has to stay the same, byte for byte, and a check of each pull request fails when only one of them changes. [Changing the phone protocol](changing-the-protocol.md) has the steps.

**Wire compatibility.** An additive change keeps `PROTOCOL_VERSION`, so mixed versions work together. A breaking change raises it. The version is bound into the Noise prologue, so all peers must then upgrade together. A new capability verb is additive. A desktop with the unsupported-verb refusal (see [Capability Verbs](capability-verbs.md#capability-verbs-1)) answers an unknown verb with the code `unsupported-verb`, so a newer phone can tell that the desktop is old. An older desktop drops the frame silently.

## See Also

- [Changing the phone protocol](changing-the-protocol.md) - How a message is added or changed, and what an older phone or desktop does with it.
- [Mobile Companion App Research](../../research/mobile-companion-app.md) - Full product rationale, transport decision (relay-first), security architecture, notification design, and phasing this doc summarizes.
- [Mobile Bridge](../../architecture/ipc/app-channels.md#mobile-bridge-14-channels) - Message table.
- [Settings](../../settings/index.md) - `mobileBridge` (`enabled`, `relayMode`, `relayUrl`). `crates/shared/domain/src/mobile_bridge.rs` resolves and validates the relay address.
- [Board Integration](../boards.md) - The analogous per-provider adapter pattern this bridge's `Transport` trait mirrors in spirit.

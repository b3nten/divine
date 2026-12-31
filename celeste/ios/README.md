# Celeste for iPhone and iPad

Native SwiftUI client for iOS 26 or newer. [Screenshots](../screenshots/README.md) · [Server and CLI](../README.md)

## Install and pair

1. Put the computer and phone on the same trusted Tailscale network. Make sure `tailscale ip -4` on the computer returns **one** address in `100.64.0.0/10`. The server needs the CLI on its PATH; macOS also checks `/Applications/Tailscale.app/Contents/MacOS/Tailscale`. Use a normal OS network interface, not userspace-only networking.
2. Build the host from this checkout (`cargo build --release -p celeste`, executable `target/release/celeste`). When replacing an older daemon, finish outstanding work and run `celeste server down` once. Set up a [provider](../README.md#try-it) on the computer before creating model threads. The app never needs the provider key.
3. Open `ios/Celeste.xcodeproj` in Xcode 26 or newer with the iOS platform and Metal Toolchain installed. Select the **Celeste** app target, select your development team under Signing & Capabilities and change the bundle identifier if needed. Pick your iPhone or iPad and Run. For a first install, enable Developer Mode and trust your signing identity if prompted. No Swift packages or SSH setup required.
4. On the host, run `celeste remote up`. Scan the QR **inside Celeste** or paste the entire `celeste1 …` line. Only use a code from your own computer. On a simulator or device without camera scanning, use paste. Check `celeste remote status` for the current address without revealing the secret.
5. Leave the computer awake and online. When finished, run `celeste remote down`. This revokes **all** devices using the pairing, not the local daemon or ongoing agent work. Another `up` after `down` creates a new certificate, port assignment and secret. While already running, `up` reprints the existing pairing. If the address changes, restart remote access and pair again.

## Trust boundary

The phone is a **full-access client**. Treat the QR and text as shell credentials. Don't share them, redirect them to logs or check them into a repository. Restrict your tailnet grants to your own devices. The app stores the pairing in the unlocked, this-device-only Keychain. Disconnect in Library forgets it locally; only `remote down` or stopping the daemon revokes it. If the phone is lost, disable that device in Tailscale and run `remote down` on the computer.

The local listener stays on loopback with its existing challenge protocol. A separate HTTPS/WSS listener is bound only to the address reported by Tailscale and rejects non-tailnet IPv4 peers. It doesn't modify Tailscale, forward ports, use Serve/Funnel, or require a public certificate. The pairing includes `IPv4:port`, the SHA-256 fingerprint of an ephemeral TLS certificate and a separate random 256-bit token. The client pins the exact certificate, anchors that connection's trust evaluation to it, and sends the bearer only over TLS. iOS requires an App Transport Security exception for custom trust on non-loopback IPs. `Info.plist` scopes it to `100.64.0.0/10` (the shared address range used by Tailscale). Celeste still requires HTTPS/WSS and refuses redirects; don't install the host certificate on your device. The server holds this pairing in memory. There is no per-device access list. Anyone with the code **and network access** can operate as the daemon user, including running commands outside workspace folders. This is not a sandbox.

Remote controls are available only on the authenticated loopback API of a server that opted in (`with_remote_control`, enabled by the Unix CLI). Remote mode won't start with `read_only_workspace` set. Agent thread permissions are still enforced on agent actions, **not** on your direct file, Git or shell actions. Git hooks and repository configuration can run code as you. Use trusted workspaces. Shutting down a listener does not undo changes, cancel all in-flight operations or stop deliberately detached programs.

## Working away from the computer

- **Library:** Register an existing absolute host directory. The folder must already exist. Start a session and select a model and thread permissions, or return to an existing conversation. You can fork, promote, rename and delete threads. Old unbound workspaces have no folder tools.
- **Chat:** The app speaks the daemon's live `/v3/live` snapshot + event protocol. Reopening a thread reattaches to ongoing work. Queue, steer, cancel, review approvals, attach images/PDFs, or compact history. The Metal halo in the upper half uses the Metal translation of Bed’s `bed/celeste/halo.wgsl` (Naga 30.0.2, no runtime dependency). Its six live palettes fade out to zero at idle. Reduce Motion freezes the active phase at time zero. The floating chat and terminal controls share a separate, lighter Metal effect.
- **Files:** Browse, create or edit UTF-8 text up to 1 MiB. Save checks the revision before replacement; don't rely on it as a lock against simultaneous writers. Large text offers a 64 KiB preview, binary previews are capped at 8 MiB. Symlinks and hard-linked edit targets are refused. Treat local Quick Look temporary previews as sensitive.
- **Git:** Use a workspace at the repository root. Review individual changes, stage or unstage, commit, switch/create branches and inspect history. Use the terminal for network operations such as `git pull` or `git push`.
- **Terminal:** A private WebSocket at `/v3/workspaces/{id}/terminal?cols=…&rows=…` carries PTY bytes in JSON/base64, resize and lifecycle events. No SwiftTerm or SSH. Swipe the floating strip sideways for additional keys. Ctrl and Alt are sticky modifiers. Leaving the view, backgrounding the app or losing the connection ends the PTY; reconnecting starts a fresh shell. For long builds use `tmux` on the host. The native emulator handles common VT sequences, colors, alternate screens and bracketed paste, not every terminal extension.

## Verification

```sh
# Pick a simulator installed on your Mac.
xcodebuild -project ios/Celeste.xcodeproj -scheme Celeste \
  -destination 'platform=iOS Simulator,name=iPhone 18 Pro' test
cargo test -p celeste-server --lib transport::
```

Run the host tests where loopback, temporary Git repositories and PTYs are permitted. For a final device check, pair on Wi-Fi, switch to cellular with Tailscale active, attach to a running thread, inspect a file and run `pwd` in Terminal. Run `remote down` from the computer and check that the old pairing no longer works.

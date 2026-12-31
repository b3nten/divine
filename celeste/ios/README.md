# Celeste for iPhone and iPad

Native SwiftUI client for iOS 26 or newer. [Screenshots](../screenshots/README.md) · [Server and CLI](../README.md)

## Install and pair

1. Put the computer and phone on the same trusted Tailscale network. Make sure `tailscale ip -4` on the computer returns **one** address in `100.64.0.0/10`. The server needs the CLI on its PATH; macOS also checks `/Applications/Tailscale.app/Contents/MacOS/Tailscale`. Use a normal OS network interface, not userspace-only networking.
2. Build the host from this checkout (`cargo build --release -p celeste`, executable `target/release/celeste`). When replacing an older daemon, finish outstanding work and run `celeste server down` once. Set up a [provider](../README.md#try-it) on the computer before creating model threads. The app never needs the provider key.
3. Open `ios/Celeste.xcodeproj` in Xcode 26 or newer with the iOS platform and Metal Toolchain installed. Select the **Celeste** app target, select your development team under Signing & Capabilities and change the bundle identifier if needed. Pick your iPhone or iPad and Run. For a first install, enable Developer Mode and trust your signing identity if prompted. No Swift packages or SSH setup required.
4. On the host, run `celeste remote up`. Scan the QR **inside Celeste** or paste the entire `celeste1 …` line. Only use a code from your own computer. On a simulator or device without camera scanning, use paste. Check `celeste remote status` for the current address without revealing the secret.
5. Leave the computer awake and online. After a rebuild or `celeste server down`, start the daemon with `celeste server up`. It reopens the listener with the same code. When upgrading from a version that only kept the code in memory, pair once with the new server.

If Tailscale was offline at startup or the saved port was busy, fix that and run `celeste remote up` to retry with the saved code. If the Tailscale IPv4 address changed permanently, run `celeste remote down` followed by `celeste remote up` and pair again.

## Trust boundary

The phone is a **full-access client**. Treat the QR and text as shell credentials. Don't share them, redirect them to logs or check them into a repository. Restrict your tailnet grants to your own devices. The app stores the pairing in the unlocked, this-device-only Keychain. Disconnect in Library forgets it on that device. **`celeste remote down` revokes the pairing for all devices**, even with the daemon stopped. The next `celeste remote up` creates a new certificate and token. If the phone is lost, disable that device in Tailscale and run `remote down` on the computer.

The local listener stays on loopback with its existing challenge protocol. A separate HTTPS/WSS listener is bound only to the address reported by Tailscale and rejects non-tailnet IPv4 peers. It doesn't modify Tailscale, forward ports, use Serve/Funnel, or require a public certificate. The pairing includes `IPv4:port`, the SHA-256 fingerprint of the host’s TLS certificate and a separate random 256-bit token. The client pins the exact certificate, anchors that connection's trust evaluation to it, and sends the bearer only over TLS. iOS requires an App Transport Security exception for custom trust on non-loopback IPs. `Info.plist` scopes it to `100.64.0.0/10` (the shared address range used by Tailscale). Celeste still requires HTTPS/WSS and refuses redirects; don't install the host certificate on your device. The server saves the address, certificate, private key and token in the owner-only file `storage/remote.ron` under its config directory. Treat backups of this file like the pairing code. There is no per-device access list. Anyone with the code **and network access** can operate as the daemon user, including running commands outside workspace folders. This is not a sandbox.

Remote controls are available only on the authenticated loopback API of a server that opted in (`with_remote_control`, enabled by the Unix CLI). Remote mode won't start with `read_only_workspace` set. Agent thread permissions are still enforced on agent actions, **not** on your direct file, Git or shell actions. Git hooks and repository configuration can run code as you. Use trusted workspaces. Shutting down a listener does not undo changes, cancel all in-flight operations or stop deliberately detached programs.

## Working away from the computer

- **Library:** Register an existing absolute host directory. The folder must already exist. Tap a session to open its main conversation. The workspace menu next to New Session opens Files, Git and Terminal. It also lets you set the main and worker model defaults shared with the TUI. Tap New Session to start with those defaults. Swipe a session to rename or delete it. Old unbound workspaces have no folder tools.
- **Threads:** Use the list button in chat to switch threads or start another with the saved defaults. Unsent drafts stay with each thread while the session is open. Rename, fork, promote or delete the current thread from its chat menu. The composer has separate controls for the main model, worker model, permission and approval. Each model has its own reasoning setting. Choose None in the worker model list to disable delegation. These changes apply only to the current thread.
- **Favorites** — Tap the star beside a model in either picker to add or remove it. Both pickers and the TUI share one list. Favorites include reasoning. To save a different reasoning level, choose it and tap Update Favorite Reasoning. Star changes save immediately, independently of your thread and default selections.
- **Chat:** The app speaks the daemon's live `/v3/live` snapshot + event protocol. Reopening a thread reattaches to ongoing work. Queue, steer, cancel, review approvals, attach images/PDFs, or compact history. Contiguous reasoning and tool steps fold into expandable `WorkBurst` summaries with proportional DNA bars. The Metal halo (`Chat/Halo.metal`) renders a Bayer-dithered pixel-art celestial sky while a turn is actively running and fades to sleep when idle (matching bEd), with optional gyroscope tilt parallax and a live Visual Vibe dial (`Clean`, `Angelcore`, `Full CRT`). The floating Liquid Glass composer and terminal tool docks carry an interior Bayer-dithered pixel holofoil shader (`Theme/AngelcoreShaders.metal`). Reduce Motion freezes animated shaders at time zero.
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

Run the host tests where loopback, temporary Git repositories and PTYs are permitted. For a final device check, pair on Wi-Fi, switch to cellular with Tailscale active, attach to a running thread, inspect a file and run `pwd` in Terminal. Restart the daemon and refresh Library without scanning another code. Run `celeste remote down` from the computer and check that the old pairing no longer works after another restart.

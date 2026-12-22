# Session Widget

**See which of your Claude Code sessions needs you, without switching windows.**

A small floating card for Windows, macOS and Linux that stays above your other windows and lists
every active Claude Code chat, with one line on what each is doing: on this computer, on your other
computers and in the cloud. Open it from any Claude Code session with `/widget`.

<img src="docs/card.png" width="300" alt="The card listing chats, some with subchats under them" />

## Install

You need Windows 10 or 11 (64-bit), macOS 11 or newer, or Linux with a desktop, and a recent Claude Code:
2.1.354 works, 2.1.234 and older are too old. `claude --version` shows yours.

On Linux that means a 64-bit Intel or AMD computer with Ubuntu 22.04, Debian 12, or another system at least that new,
and WebKitGTK 4.1. Many desktops have it already; if not, `/widget` says so. To install it:

| System | Command |
| --- | --- |
| Ubuntu, Debian | `sudo apt install libwebkit2gtk-4.1-0` |
| Fedora | `sudo dnf install webkit2gtk4.1` |
| Arch | `sudo pacman -S webkit2gtk-4.1` |

In a terminal session of Claude Code:

```
/plugin install session-widget --marketplace RobbeHeynderickx/session-widget
```

From a shell:

```
claude plugin marketplace add RobbeHeynderickx/session-widget
claude plugin install session-widget@session-widget
```

In the desktop app: click + next to the prompt box, then Plugins, Add marketplace with
`RobbeHeynderickx/session-widget`, then Add plugin.

## Use

- `/widget` opens the card. The first time, it downloads the app (a few MB) from this
  repository's releases, checks it against the fingerprint in the plugin, and opens it.
- The number at the top counts what matters most: sessions waiting for you, else finished ones you have not opened yet, else working.
- Only active chats are listed. One where nothing happens, and that you have seen, goes away until it does something again.
- To take a chat off the card, point at it and click the minus on its right. `/widget-add` opens the card with the chats you removed: click one to put it back, then Done. A removed chat stays away until then, also when it needs you.
- The sun or moon at the top switches between light and dark. Until you use it, the card follows your system.
- Drag it by its top bar, resize it with the bottom-right corner or any edge, close it with ✕. It remembers its place.
- Click a chat to open it. A chat in the Claude desktop app opens there; for one in a terminal, the terminal's window comes to the front (the window, not the tab).
- New chats come at the bottom, and every chat keeps its place. Drag one up or down to choose your own order. Subchats move along with their chat. With the keyboard: Tab to a chat, Enter opens it, Alt+↑ or Alt+↓ moves it.
- A chat started from another chat stands under it, with a line between them. If that other chat is not on the card, the row says "from" and its name.
- It stays open when you close the session you started it from.

| Mark | Meaning |
| --- | --- |
| violet tile, bars | working; the second line says on what |
| orange, **?** | has a question or a decision for you, such as a proposed session; the second line is the question |
| yellow, **✓** | wants your approval; the second line says for what |
| yellow, list | has a plan ready for your approval |
| red, **!** | stopped by an error or a usage limit |
| orange, half disc | waiting for you, reason unknown |
| green tile, dot | finished, and you have not opened it since |
| grey tile, hourglass | waiting for a chat it started to finish; the second line says which. A green dot on the corner: it finished something first, and you have not opened it since |

The small sign on the right says where the session is:

| Sign | Meaning |
| --- | --- |
| `</>` | Claude Code in the desktop app or VS Code |
| `>_` in a filled window | Claude Code in a terminal, or started by a script |
| speech bubble | Cowork (see Limits) |
| blue screen | Claude Code on another computer of yours |
| blue cloud | Claude Code in the cloud |

## What it reads

The card reads Claude's own session records (`~/.claude/sessions`) and the last 64 KB of
each running session's log (`~/.claude/projects`), every two seconds. The chats you removed, your order and the card's place are kept in `~/.session-widget`. From the
Claude desktop app's own log (`main.log`) it takes three things: which chat is open, when a
chat finished, and whether a permission question is open. From the app's own files it also takes
which chat was started from which (`claude-code-sessions`), and the list of remote chats it last
fetched (its `IndexedDB` folder), with this computer's name in that list from `~/.claude.json`. It changes nothing in any of
these and sends nothing over the network. The only download is the app itself, by `/widget`.

These files are Claude's internal format and can change in any update. If that happens the
card says it can't read the session data. The link that opens a chat in the desktop app is internal too.

## Limits

- Remote chats come from the Claude desktop app, so they need that app, and are as fresh as its
  last look: it can go ten minutes or more without one. Older news says so ("9 min ago"), and after twelve hours it is
  dropped. Chats on another computer show while that computer is connected through Remote Control.
- Which chat started which is only known for chats in the desktop app and remote ones.
- No claude.ai chats, in a browser or in the desktop app, and no sessions inside WSL. Cowork normally keeps its sessions in a sandbox
  of its own, where the card cannot see them; tasks it runs in the cloud show while they work or wait for you.
- One Claude config folder: the one used by the session that opened the card.
- Older versions of Claude Code do not always record their state. For those the card goes by the session's log and, for a command, by whether it runs. An approval for a command or a file edit shows after ten seconds; one for another tool, such as a web page, looks like work.
- A finished session counts as a question when one is near the end of its last message, so now and then a rhetorical question will too. So does a request to report back ("tell me when it is saved"), in English and Dutch.
- The desktop app's dialogs inside a tool count as waiting for you too.
- For a terminal the card only knows that its window was in front, not which tab, and only notices sessions that finish while the card is open.
- It cannot cover a game in exclusive full-screen.
- On Linux with Wayland, now the usual kind of desktop, apps cannot see each other's windows. Clicking a chat in a terminal then
  brings no window forward, and a finished one keeps its mark until you click it on the card. The card itself goes
  through X11 (XWayland), because Wayland lets no app stay on top; a desktop without that can put it behind other windows.
- There is no version for Linux on ARM.
- The app is not signed by a registered publisher.

## Remove

Close the card, run `claude plugin uninstall session-widget@session-widget`, and delete the
folder `.session-widget` in your home folder.

## Compatibility

Does the card open, and stay open after its session is closed?

| Where | Claude version | Result |
| --- | --- | --- |
| Windows, desktop app Code tab | | not checked yet |
| Windows, terminal | | not checked yet |
| macOS, desktop app Code tab | | not checked yet |
| macOS, terminal | | not checked yet |
| Linux, desktop app Code tab | | not checked yet |
| Linux, terminal | | not checked yet |

## Build it yourself

With [Rust](https://rustup.rs) installed: `cargo test` and
`cargo build --release --features tauri/custom-protocol` in `app/`. On Linux, first `sudo apt install libwebkit2gtk-4.1-dev`.

## License

[MIT](LICENSE)

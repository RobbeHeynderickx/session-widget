# Session Widget

A small floating card that stays above your other windows and lists every Claude Code
session running on this computer, with one line on what each is doing. Open it from any
Claude Code session with `/widget`.

![The card listing five sessions](docs/card.png)

## Install

You need Windows 10 or 11 (64-bit), or macOS 11 or newer, and a recent Claude Code:
2.1.354 works, 2.1.234 and older are too old. `claude --version` shows yours.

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
- The number at the top counts what matters most: sessions waiting for you, else working, else idle.
- Drag it by its top bar, resize it with the bottom-right corner or any edge, close it with ✕. It remembers its place.
- Click a chat to open it. A chat in the Claude desktop app opens there; for one in a terminal, the terminal's window comes to the front (the window, not the tab).
- Drag a chat up or down to choose your own order. From then on chats stay where you put them, and new ones appear on top. With the keyboard: Tab to a chat, Enter opens it, Alt+↑ or Alt+↓ moves it.
- It stays open when you close the session you started it from.

| Mark | Meaning |
| --- | --- |
| violet tile, bars | working; the second line says on what |
| orange, **?** | has a question or a decision for you; the second line is the question |
| yellow, **✓** | wants your approval; the second line says for what |
| yellow, list | has a plan ready for your approval |
| red, **!** | stopped by an error or a usage limit |
| orange, half disc | waiting for you, reason unknown |
| ring | idle |

## What it reads

The card reads Claude's own session records (`~/.claude/sessions`) and the last 64 KB of
each running session's log (`~/.claude/projects`), every two seconds. It changes nothing
there and sends nothing over the network. The only download is the app itself, by `/widget`.

These files are Claude's internal format and can change in any update. If that happens the
card says it can't read the session data. The link that opens a chat in the desktop app is internal too.

## Limits

- Claude Code sessions on this computer only: no claude.ai chats in a browser, no cloud
  sessions, no sessions inside WSL.
- One Claude config folder: the one used by the session that opened the card.
- What a session needs comes from Claude itself. Older versions do not record it, and then the card can only say working, waiting or idle.
- A finished session counts as a question when its last message ends with one, so now and then a rhetorical question will too.
- It cannot cover a game in exclusive full-screen.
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

## Build it yourself

With [Rust](https://rustup.rs) installed: `cargo test` and
`cargo build --release --features tauri/custom-protocol` in `app/`.

## License

[MIT](LICENSE)

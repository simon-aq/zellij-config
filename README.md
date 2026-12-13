# zellij-config

My [Zellij](https://zellij.dev) setup: the terminal workspace I use to run several
AI coding agents (Claude Code sessions) side by side on a remote Linux server.

It is built around one idea: the terminal belongs to the program inside the pane.
Zellij starts **locked**, so every key reaches the agent or editor; moving between
panes and tabs still works without unlocking.

![Zellij with the three-zone status bar](docs/screenshot.png)

## What is in it

| File | What it does |
|---|---|
| `config.kdl` | Locked by default, Catppuccin Mocha theme, `Alt+arrows` between panes, `Ctrl+Alt+←/→` between tabs, `Alt+i` attention inbox |
| `layouts/agents.kdl` | Default layout: a one-line status bar on top, split in three zones |
| `scripts/sys.sh` | CPU and RAM figures for the status bar |
| `install.sh` | Fetches [zjstatus](https://github.com/dj95/zjstatus) (pinned, checksum verified) and links this folder as `~/.config/zellij` |

The status bar (zjstatus):

- **left**: current mode (`LOCKED`, `NORMAL`, `PANE`, ...) and session name
- **centre**: tabs
- **right**: CPU and RAM of the machine, clock

## Install

Requires Zellij 0.46 or later, `bash`, `curl` and `sha256sum`.

```sh
git clone https://github.com/simon-aq/zellij-config.git
cd zellij-config
./install.sh
zellij
```

An existing `~/.config/zellij` is moved aside, never deleted. On the first start Zellij
asks whether zjstatus may read its state and run the stats script: press `y`.

## Keys

| Keys | Action |
|---|---|
| `Alt+←/→/↑/↓` | Move between panes (at the edge, `←`/`→` move to the next tab) |
| `Ctrl+Alt+←/→` | Previous / next tab |
| `Alt+i` | Attention inbox: which agent, in which tab and session, needs you (Claude Code reports it natively) |
| `Ctrl+g` | Unlock Zellij's own modes; `Ctrl+g` again to lock |

Once unlocked, the usual Zellij modes apply: `p` panes, `t` tabs, `n` resize, `s` scroll,
`o` sessions.

## Roadmap

- An agents sidebar plugin (Rust, WebAssembly): one row per coding agent with its state
  and the time since its last message, fed by Claude Code hooks through `zellij pipe`.

## License

MIT

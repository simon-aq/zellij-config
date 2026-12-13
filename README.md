# zellij-config

My [Zellij](https://zellij.dev) setup: the terminal workspace I use to run several
AI coding agents (Claude Code sessions) side by side on a remote Linux server.

It is built around one idea: the terminal belongs to the program inside the pane.
Zellij starts **locked**, so every key reaches the agent or editor; moving between
panes and tabs still works without unlocking.

The second idea: with several agents running, what matters is which one needs me.
Every tab shows what its agents are doing, and the bar counts what needs me across
all sessions. Claude Code reports its own state to Zellij, so this needs no hooks.

![Tabs marked by agent state, the count of what needs me, and the attention inbox](docs/screenshot.png)

## What is in it

| File | What it does |
|---|---|
| `config.kdl` | Locked by default, Catppuccin Mocha theme, `Alt+arrows` between panes, `Ctrl+Alt+←/→` between tabs, `Alt+i` attention inbox |
| `layouts/agents.kdl` | Default layout: Zellij's own bar on top, with agent-state markers on every tab |
| `install.sh` | Links this folder as `~/.config/zellij` |

The bar:

- **left**: session name, current mode (`LOCKED`, `NORMAL`, `PANE`, ...) and tabs. Each tab
  carries a marker for its agents: `●` needs you, `◐` working, `✓` done
- **right**: what needs you across every session, for example `● 1 need you · 1 running`.
  Click it or press `Alt+i` for the attention inbox; `Enter` on an item jumps to that pane

## Install

Requires Zellij 0.46 or later. The state markers work with any program that reports
[OSC 7501](https://zellij.dev/documentation/inbox-integrations.html), Claude Code 2.1.295
or later among them.

```sh
git clone https://github.com/simon-aq/zellij-config.git
cd zellij-config
./install.sh
zellij
```

An existing `~/.config/zellij` is moved aside, never deleted.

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

- An agents sidebar plugin (Rust, WebAssembly): a pinned panel with one row per coding agent
  across all sessions, its state and the time since it last changed, built on Zellij 0.46's
  attention events, so it needs no agent hooks.

## License

MIT

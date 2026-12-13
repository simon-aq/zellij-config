# zellij-config

My [Zellij](https://zellij.dev) setup: the terminal workspace I use to run several
AI coding agents (Claude Code sessions) side by side on a remote Linux server.

It is built around one idea: the terminal belongs to the program inside the pane.
Zellij starts **locked**, so every key reaches the agent or editor; moving between
panes and tabs still works without unlocking.

The second idea: with several agents running, what matters is which one needs me.
A sidebar lists every agent in every session, what needs me first, with how long ago
each one last changed; every tab carries the state of its agents. Claude Code reports
its own state to Zellij, so none of this needs hooks.

![Tabs marked by agent state, the count of what needs me, and the attention inbox](docs/screenshot.png)

## What is in it

| File | What it does |
|---|---|
| `config.kdl` | Locked by default, Catppuccin Mocha theme, `Alt+arrows` between panes, `Ctrl+Alt+←/→` between tabs, `Alt+i` attention inbox |
| `layouts/agents.kdl` | Default layout: the agents sidebar on the left, Zellij's own bar on top with agent-state markers on every tab |
| `plugins/agents-sidebar/` | The agents sidebar, a Zellij plugin in Rust compiled to WebAssembly ([below](#the-agents-sidebar)) |
| `flake.nix` | Nix dev shell: Rust with the `wasm32-wasip1` target, and Zellij 0.46 |
| `install.sh` | Links this folder as `~/.config/zellij` and installs the sidebar |

The bar:

- **left**: session name, current mode (`LOCKED`, `NORMAL`, `PANE`, ...) and tabs. Each tab
  carries a marker for its agents: `●` needs you, `◐` working, `✓` done
- **right**: what needs you across every session, for example `● 1 need you · 1 running`.
  Click it or press `Alt+i` for the attention inbox; `Enter` on an item jumps to that pane

## The agents sidebar

One row per coding agent, in every Zellij session on the machine:

```text
 agents                        ● 2

 ●       work · api           now
 ●     client · billing       12m
 ⠸       work · web           now
 ✓       work · docs           3h
 ○       side · bash           2d
```

- **icon**: `●` needs you, `✗` failed, a spinner while working, `✓` done, `○` idle
- **order**: what needs you first, then by most recent change
- **age**: time since the agent last reported or changed state
- **jump**: click a row, or focus the sidebar (`Alt+←`) and press `Enter`; it switches
  session when the agent runs in another one

How it works: Zellij 0.46 tracks the state each program reports through OSC 7501. The
plugin reads the panes of the current session (idle agents included) and Zellij's
cross-session attention list for the others (Zellij does not share idle state across
sessions, so idle agents show only for the current session). No agent hooks, no daemon.

The row logic (order, ages, centring) lives in `plugins/agents-sidebar/core`, apart from
the Zellij bindings, and is unit-tested on the host: `cargo test -p agents-core`.

Options, set on the plugin in a layout:

| Option | Default | Meaning |
|---|---|---|
| `now_label` | `now` | Text for "changed less than a minute ago" |

Build it yourself: `plugins/agents-sidebar/build.sh` (uses the Nix dev shell when Nix is
installed, otherwise a Rust toolchain with `rustup target add wasm32-wasip1`).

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

`install.sh` downloads the sidebar from this repo's releases (pinned version, sha256
checked) and links this folder as `~/.config/zellij`; an existing one is moved aside, never
deleted. On the first start Zellij asks whether the sidebar may read its state and switch
panes: press `y`.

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

- A key that jumps to the agent that has waited longest for you.

## License

MIT

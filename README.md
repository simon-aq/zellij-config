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
| `config.kdl` | Locked by default, Catppuccin Mocha theme, `Alt+arrows` between panes, `Ctrl+Alt+←/→` between tabs, `Alt+i` attention inbox, `Alt+x` hides a child task |
| `layouts/agents.kdl` | Default layout: the agents sidebar on the left, the top bar above the terminals |
| `plugins/agents-sidebar/` | The agents sidebar, a Zellij plugin in Rust compiled to WebAssembly ([below](#the-agents-sidebar)) |
| `plugins/top-bar/` | The top bar: flat tabs, child tasks, close a tab without losing work ([below](#the-top-bar)) |
| `plugins/core/` | Logic shared by both plugins, unit-tested on the host |
| `layouts/task.sh` | Opens one Claude Code task in its own tab, as a relay, or as a child ([below](#tasks)) |
| `layouts/zj.sh` | `zellij`, with any new server in a systemd scope of its own ([below](#memory)) |
| `layouts/relayout.sh` | Rebuilds a running session from its layout and resumes its Claude Code sessions |
| `layouts/close-tab.sh` | Ends the Claude Code sessions under some panes the way `/exit` does, then waits |
| `plugins/reload.sh` | Rebuilds the plugins and reloads them in every running session, in place |
| `plugins/build.sh` | Builds both plugins and installs them where the layouts load them from |
| `flake.nix` | Nix dev shell: Rust with the `wasm32-wasip1` target, and Zellij 0.46 |
| `install.sh` | Links this folder as `~/.config/zellij` and installs both plugins |

Tests: `cargo test -p agents-core` (in `plugins/`) for the plugins' logic, and
`layouts/tests/*.sh` for the scripts (each exits 0 when every case passes).

## The agents sidebar

From the top: the spaces, each with its agents under it, then Claude's usage and the machine.

```text
 spaces  2
 ● client
 └─ ● billing                   12m
 ⠸ work
 ├─ ⠸ api                       now
 │  └─ ✓ api: migrations         2m
 │       tests pass, PR opened
 └─ ○ docs                       3h

 ──────────────────────────────────
 claude
 5h   ▮▮▮▯▯▯▯▯▯▯  32%  2h 05m
 7d   ▮▯▯▯▯▯▯▯▯▯   4%  07:00 Fri
 left €16.27            €44.21
                          IN   OUT
 opus 5.5         65%    77M  361k
 sonnet 5.5       34%    27M  130k
 subagents        36%    40M  238k
 auto jobs         7%   2.9M   11k
```

- **spaces**: one row per Zellij session, the current one highlighted, with the most urgent
  state of its agents; click one to switch to it. By the title, a peach pill counts the agents
  that wait for you, across every session; no pill when none does
- **agents**: under each space, a tree with one row per agent: its state, its tab, and how
  long ago it last changed. `●` needs you, `✗` failed,
  a spinner while working, `✓` done, `○` idle. Click a row, or focus the sidebar (`Alt+←`)
  and press `Enter`, to jump to that agent in whatever session it runs
- **child tasks** (agents `layouts/task.sh -p` opened floating over a tab) hang under the
  tab's own agent, each by its own name, with the last note it reported on the line below
- **1d**, a third bar under `5h` and `7d`: how far today is into the week's even pace, as a
  pace (it passes 100% and never blocks anything). The week is the seven-day limit's, cut into
  24-hour slices from its reset; each day's share is a seventh of the limit (14,3 points). The
  figure is the limit's percentage minus the shares of the days already over, against today's
  share, so a day that went over its share starts the next one above 0 (day 1 at 16% shows day 2
  at 12%), and reaching 100% means the week is exactly on pace. A day under its share is not
  credited: the figure stops at 0. It needs no history, so it is always exact. The limit's
  percentage is a whole number: one point is 7% of the day's share
- **usage breakdown**: where this week's usage went since the seven-day limit last reset, in a
  framed box drawn over the sidebar, right above the usage rows, when the mouse moves over the `claude`, `5h`, `7d`, `1d` or
  credits rows (or clicks one). It stays up while the mouse rests on it or on those rows and goes
  as soon as the mouse moves onto anything else in the sidebar (a terminal gives no "mouse left"
  event, so after 30 seconds with no mouse event at all it also goes, for a mouse that left the
  pane). One row each: every Claude model with its version (`opus 5.5`), then `subagents` (the helpers a
  session launches) and `auto jobs` (headless `claude -p` runs); both overlap the models. Name, share (in the column of the limits' shares above; amber from
  half), and at the right what it read (`IN`, yellow, cache included: it is almost all of it)
  and wrote (`OUT`, green), the two words once in a header row. Made by `claude-usage --summary` from the local
  session logs (dotfiles `home/scripts/claude-usage`), rewritten at most every five minutes
  into `~/.claude/cache/usage-breakdown.json`, left out once it is an hour old. The shares are a
  relative weight, not your quota
- **usage**: Claude's five-hour window and week, as ten blocks of 10% (green, amber, red),
  the share used, and the time left (`2h 05m`) or the hour and day of the reset (`07:00 Fri`). Read from
  a file a Claude Code statusline script writes (default `~/.claude/cache/rate-limits.json`).
  Under them, two plain counters on one line (no bars: they only count one way) for the paid usage credits
  ("extra usage"): `left`, what is left of the credits bought (`€16.27`, amber under €20, red
  under €10), and the month's spend, bare, in the column of the bars' times (`€44.21`). Claude's usage endpoint gives
  only the spend, so the fetcher counts `left` down from a figure set by hand
  (`extra-usage.sh --set-remaining 16.27`, again after buying more). Read from
  `~/.claude/cache/extra-usage.json` (`{"at": <unix s>, "extra_usage": {…}, "remaining":
  <minor units>}`), left out once that file is six hours old. The section is left out with
  neither file
- **openrouter**: the pay-as-you-go balance on one line, what is left and what was spent,
  side by side (`left $9.78 / $41.22`; the left in red under $5), read from `~/.claude/cache/openrouter-credits.json` (`{"at": <unix s>,
  "openrouter": {"total_credits": 50, "total_usage": 41.22}}`, as OpenRouter's credits endpoint
  gives it); same six-hour staleness
- **perplexity**: the plan's name and its weekly allowance as a bar with when it resets, then the
  credits on top of the plan (`left 1,234 of 2,000`, amber under 800, red under 400) and when they
  end. Read from `~/.claude/cache/perplexity-usage.json` (`{"at": <unix s>, "perplexity": {"plan":
  "pro", "used_pct": 60, "resets_at": <unix s>, "credits": 1234.56, "granted": 2000, "credits_end":
  <unix s>}}`), which a fetcher of yours writes; same six-hour staleness
- **backblaze backup**: the title, and below it a block bar of what the storage bucket holds against its cap
  (`used ▮▮▮▮▮▮▮▮▮▮ 103% 10.3/10G`; green, amber from 60%, red from 90%, past 100% when the cap
  is exceeded, which is when a provider refuses uploads), and under it `last 1a2bd37b 12-03 02:03`:
  the newest backup's snapshot id (ending under the shares) and when it was saved, red once it is over 48 hours old or when
  there is none. Read from
  `~/.claude/cache/backup-bucket.json` (`{"at": <unix s>, "backup": {"bucket": "name",
  "used_bytes": 10326306818, "cap_bytes": 10000000000, "last_at": <unix s>, "last_id":
  "1a2bd37b"}}`), which a fetcher of yours writes; the
  cap is whatever your provider's billing page says, since most providers do not expose it by
  API. Never hidden for being old: after three hours the title shows `⚠ Nh` in red, because a
  bucket nobody can read any more is the case this section is for
- **wsl backup**: the copy of the backup kept on the workstation: `last 9ade464b 12-19 15:04` (when its
  last run succeeded and its newest snapshot's id; red after 48 hours) and `size 3.3G`. Read from the
  same file, under `"wsl": {"last_at": <unix s>, "last_id": "9ade464b", "size_bytes": 3296270337}`;
  the id and size are missing while the workstation was off when the fetcher looked
- **machine**: cpu (one-minute load against the CPUs), ram, swap and the root disk as the
  same blocks, and `slow N%` by the title while every task waits on memory or the disk
  (PSI `full avg10`, amber from 5%, red from 20%)
  Hovering or clicking these rows opens a framed popup right above them (same rules as the usage
  breakdown): every CPU's busy share as it is now (`c0`, `c1`...; more than fit are counted in a
  last row) and the disks' busy share (the share of the second in which a request was in flight, like `%util` of iostat: 100% means the disk never rested, not that its bandwidth is spent) with read and write per second, refreshed every second while it is up. Rates
  come from two readings of `/proc/stat` and `/proc/diskstats` (whole disks only, not partitions,
  device-mapper volumes or zram); until two exist it says `reading…`

Where the rows come from (Zellij 0.46): in the current session, every pane whose program
reports its state through OSC 7501, idle agents included; in other sessions, the panes
Zellij's attention inbox tracks there (Zellij does not share idle state across sessions),
plus the child tasks `task.sh` recorded in `~/.cache/zellij-config/children/`.

Options, set on the plugin in a layout (all optional):

| Option | Default | Meaning |
|---|---|---|
| `host_label` | (none) | Badge on the first row naming the machine |
| `usage_file` | `~/.claude/cache/rate-limits.json` | Where the usage limits are read from |
| `usage_title` | `claude` | Title of the usage section |
| `extra_file` | `~/.claude/cache/extra-usage.json` | Where the usage credits are read from |
| `openrouter_file` | `~/.claude/cache/openrouter-credits.json` | Where the OpenRouter balance is read from |
| `perplexity_file` | `~/.claude/cache/perplexity-usage.json` | Where the Perplexity plan and credits are read from |
| `backup_file` | `~/.claude/cache/backup-bucket.json` | Where the backup bucket's use is read from |

## The top bar

```text
  api    billing ▾2    docs              ✗ 1 failed   work   my-server
```

- the tabs as flat blocks, the current one highlighted; a tab whose agent needs you or
  failed gets a marker; a tab running an agent is named after it. Click a tab to go to it,
  or the `+` after them for a new tab
- a tab with child tasks gets `▾N`, coloured by what they add up to (amber needs you, red
  failed, grey working, green done). Click it for a menu of them and pick one to show it
  floating over the tab; its `✕`, a click outside it or `Alt+x` hides it again
- right-click a tab to close it: it turns red for three seconds, and a click then ends each
  Claude Code in it the way `/exit` does (its SessionEnd hooks run), waits up to 30 s, and
  closes the tab
- on the right: how many agents failed in every session, the input mode while
  it is not locked, the session, and a badge naming the machine

Options: `host_label`, `failed_label`, `close_label`, `working_label`,
`closing_label` (see the top of `plugins/top-bar/src/main.rs`).

## Tasks

`layouts/task.sh` opens one fresh Claude Code session per task, named `project: topic`.
A task already open is never opened twice: its tab is shown instead.

| Command | What it does |
|---|---|
| `task.sh "core: tab bar"` | A new tab running `claude -n "core: tab bar"` (first message with `-m file`) |
| `task.sh -r <pane> "core: tab bar"` | A relay: the new Claude takes that pane's place in the same tab, with its flags and Remote Control |
| `task.sh -p <pane> "core: tests"` | A child task: a hidden floating pane in that pane's tab, recorded as its child |
| `task.sh -k <pane>` | Closes a finished child: its Claude ends like `/exit`, then the pane closes. Refused (exit 4) while a live Claude in it works or waits for an answer |
| `task.sh -R` | How many more Claudes fit now (exit 3 when none) |

A new Claude opens only when the machine has room for it: memory (1.5 GiB per Claude,
`ZJ_CLAUDE_RESERVE_MIB`, counting those opened in the last ten minutes as still growing),
memory and disk stalls, CPU load, and disk space. Without room nothing opens and it says
what is short (exit 3). A relay needs no room. `ZJ_TASK_FORCE=1` opens anyway.

## Memory

Every Claude that `task.sh` opens runs in its own systemd scope (`MemoryMax`
`ZJ_CLAUDE_MEMORY_MAX`, default 4G; swap `ZJ_CLAUDE_SWAP_MAX`, 512M; `OOMPolicy=continue`):
when what it runs takes too much, the kernel kills inside that scope and the others keep
their memory.

Zellij starts a session's server from the client that asks for it, so the server lands in
the terminal's cgroup. When Zellij is started from a tmux pane that systemd caps, every
server started there shares that cap with everything its panes run. `layouts/zj.sh` is
`zellij` with any command that can start a server (no subcommand, or `attach`) run in a
scope of its own, `zellij-<date>-<pid>` (`ZJ_SERVER_MEMORY_MAX`, default 8G;
`ZJ_SERVER_SWAP_MAX`, 512M); `relayout.sh` does the same for the session it starts.
Without arguments it attaches to session `main`, creating it. Without a user systemd both
run plain `zellij`.

Never run `zellij attach` inside a pane of another Zellij session (a "combined view" of
several sessions). The outer server redraws the whole inner session into that pane for as
long as it runs: in a measured case the outer server grew about 15 MB a minute, to 1.5 GB in
under two hours, while servers of ordinary sessions stayed between 16 and 250 MB for days;
killing only the nested client stopped the growth at once. To reach another session from the
one you are in, click its name in the agents sidebar (it switches the client, no second
client is started), or open the session manager.

## Keeping sessions current

- `plugins/reload.sh [--no-build] [session...]` rebuilds the plugins and reloads them in
  every tab of every running session; nothing closes. A session nobody is attached to is
  skipped: Zellij cannot reload a plugin without a client.
- `layouts/relayout.sh [session [layout]]` is for what a reload cannot change, where the
  panes sit. It waits until every Claude in the session is idle, ends them like `/exit`,
  starts the session again from its layout with each Claude resuming its conversation in
  its tab, and moves the terminal over. A session nobody is attached to is simply replaced.
  `--dry-run` prints the plan.

## Install

Requires Zellij 0.46 or later. The state markers work with any program that reports
[OSC 7501](https://zellij.dev/documentation/inbox-integrations.html), Claude Code 2.1.295
or later among them.

```sh
git clone https://github.com/simon-aq/zellij-config.git
cd zellij-config
./install.sh
zellij          # or layouts/zj.sh, to start the server in a systemd scope of its own
```

`install.sh` downloads both plugins from this repo's releases (pinned version, sha256
checked) and links this folder as `~/.config/zellij`; an existing one is moved aside, never
deleted. To build the plugins yourself instead: `plugins/build.sh` (uses the Nix dev shell
when Nix is installed, otherwise a Rust toolchain with `rustup target add wasm32-wasip1`).
On the first start Zellij asks whether the plugins may read its state, switch panes and
run commands: press `y`.

## Keys

| Keys | Action |
|---|---|
| `Alt+←/→/↑/↓` | Move between panes (at the edge, `←`/`→` move to the next tab) |
| `Ctrl+Alt+←/→` | Previous / next tab |
| `Alt+i` | Attention inbox: which agent, in which tab and session, needs you (Claude Code reports it natively) |
| `Alt+x` | Hide a child task shown floating over its tab, back on the parent |
| `Ctrl+g` | Unlock Zellij's own modes; `Ctrl+g` again to lock |

Once unlocked, the usual Zellij modes apply: `p` panes, `t` tabs, `n` resize, `s` scroll,
`o` sessions.

## Roadmap

- A key that jumps to the agent that has waited longest for you.

## License

MIT

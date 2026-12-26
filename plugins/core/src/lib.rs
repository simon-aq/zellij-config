//! What the agents sidebar shows, with no Zellij types: the state of each agent, the order of
//! the rows, how long ago each agent last changed, and how a row is laid out in a given width.
//! Kept apart from the plugin so it can be tested on the host with `cargo test -p agents-core`.

use std::collections::BTreeMap;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// What an agent needs from you. The order of the variants is the order of the rows:
/// whatever needs you comes first, an agent at rest comes last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    NeedsYou,
    Failed,
    Working,
    Done,
    Idle,
}

impl State {
    /// From the state an agent reports through OSC 7501 (`state=blocked`, `state=working`...).
    pub fn from_program_state(name: &str) -> Option<State> {
        match name {
            "blocked" => Some(State::NeedsYou),
            "error" => Some(State::Failed),
            "working" => Some(State::Working),
            "done" => Some(State::Done),
            "idle" => Some(State::Idle),
            _ => None,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            State::NeedsYou => "●",
            State::Failed => "✗",
            State::Working => "◐",
            State::Done => "✓",
            State::Idle => "○",
        }
    }
}

/// Frames of the spinner drawn in place of the icon while an agent works.
pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// One coding agent, wherever it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub session: String,
    pub tab: String,
    /// Position of the tab in its session, when known (it is for the current session).
    pub tab_position: Option<usize>,
    /// The tab's id in its session: it stays when tabs move.
    pub tab_id: usize,
    pub pane_id: u32,
    /// What it works on: for a tab's agent the topic its pane's title gives (`core:
    /// claude-usage` gives `claude-usage`), if any; for a child task its own name.
    pub topic: Option<String>,
    /// Whether it floats over its tab (a child task, as `zj-task --child` opens them), when
    /// known: always in the current session; in the others only for the child tasks that
    /// zj-task recorded (see [`ChildRecord`]).
    pub floating: Option<bool>,
    pub state: State,
    /// When the agent last reported or changed state, in milliseconds since the Unix epoch.
    pub changed_ms: u64,
    pub is_current_session: bool,
    /// What the agent last said about itself with its state, as [`status_note`] reads it
    /// (`PR 432 verified; ready to merge`): the sidebar shows it under a child task, so its
    /// parent can tell one that waits on someone from one that has nothing left to do.
    pub note: Option<String>,
}

/// Rows in priority order: by state (needs you first), then the most recent change first,
/// then by name so the order never flickers between two equal rows.
pub fn sort(agents: &mut [Agent]) {
    agents.sort_by(|a, b| {
        a.state
            .cmp(&b.state)
            .then(b.changed_ms.cmp(&a.changed_ms))
            .then(a.session.cmp(&b.session))
            .then(a.tab.cmp(&b.tab))
            .then(a.pane_id.cmp(&b.pane_id))
    });
}

/// What a parent's child tasks add up to, for the one mark the parent shows: the state that
/// matters most (needs you, then failed, then working); an agent at rest counts as done.
/// None when there are no children.
pub fn fold_state(states: &[State]) -> Option<State> {
    states
        .iter()
        .map(|s| if *s == State::Idle { State::Done } else { *s })
        .min()
}

/// How long ago `then_ms` was, in the fewest characters: `now`, `7m`, `3h`, `2d`.
/// `now_label` replaces "now" (for example "ahora").
pub fn age(now_ms: u64, then_ms: u64, now_label: &str) -> String {
    let secs = now_ms.saturating_sub(then_ms) / 1000;
    match secs {
        s if s < 60 => now_label.to_owned(),
        s if s < 3_600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3_600),
        s => format!("{}d", s / 86_400),
    }
}

/// Cuts `text` to at most `max` columns, ending in "…" when it had to cut.
pub fn truncate(text: &str, max: usize) -> String {
    if text.width() <= max {
        return text.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > max - 1 {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

/// The pieces of one row, already cut to fit: the plugin only adds colours.
///
/// ```text
///  ●  session · tab          12m
/// ^^^ icon, then the label on the left; the age right-aligned in its column
/// (every row starts its label in the same column, so a list of rows reads straight down)
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowLayout {
    pub left_pad: usize,
    pub session: String,
    pub tab: String,
    pub right_pad: usize,
    pub age_pad: usize,
    pub age: String,
}

/// Columns of the icon with a space on each side: " ● ".
pub const ICON_COLS: usize = 3;
/// Blank columns always kept between the label and the age.
pub const GAP_COLS: usize = 2;
/// Blank column after the age, so it never touches the pane border.
pub const TRAIL_COLS: usize = 1;
const SEPARATOR: &str = " · ";

/// Width of the age column: wide enough for any age ("59m", "23h", "365d") and for the
/// label used for "now" (for example "ahora"), so the age is never cut.
pub fn age_columns(now_label: &str) -> usize {
    now_label.width().max(4)
}

/// Lays out `session · tab` left-aligned between the icon and the age, in `width` columns.
/// The age keeps its whole column; the tab name is cut first, then the session name.
pub fn layout_row(session: &str, tab: &str, age: &str, age_cols: usize, width: usize) -> RowLayout {
    let middle = width.saturating_sub(ICON_COLS + GAP_COLS + age_cols + TRAIL_COLS);
    let sep = SEPARATOR.width();
    let mut session = session.to_owned();
    let mut tab = tab.to_owned();
    if session.width() + sep + tab.width() > middle {
        let room_for_tab = middle.saturating_sub(session.width().min(middle / 2) + sep);
        tab = truncate(&tab, room_for_tab);
    }
    if session.width() + sep + tab.width() > middle {
        let room_for_session = middle.saturating_sub(sep + tab.width());
        session = truncate(&session, room_for_session);
    }
    let used = session.width() + sep + tab.width();
    let free = middle.saturating_sub(used);
    let left_pad = 0;
    let right_pad = free;
    let age = truncate(age, age_cols);
    let age_pad = age_cols - age.width();
    RowLayout {
        left_pad,
        session,
        tab,
        right_pad,
        age_pad,
        age,
    }
}

impl RowLayout {
    /// Total width of the row once drawn, from the icon to the trailing blank.
    pub fn width(&self) -> usize {
        ICON_COLS
            + self.left_pad
            + self.session.width()
            + SEPARATOR.width()
            + self.tab.width()
            + self.right_pad
            + GAP_COLS
            + self.age_pad
            + self.age.width()
            + TRAIL_COLS
    }

    pub fn separator(&self) -> &'static str {
        SEPARATOR
    }
}

/// Columns a text takes on screen (wide characters count twice).
pub fn text_width(text: &str) -> usize {
    text.width()
}

/// Shortest a tab name is cut to when the top bar runs out of room.
pub const MIN_TAB_NAME: usize = 4;

/// Cuts tab names so every tab fits in `room` columns. `extra[i]` is what tab `i` takes
/// besides its name (padding, marker, gap). The longest name is cut first, one column at a
/// time, never below [`MIN_TAB_NAME`]; the result can still be too wide when even that does
/// not fit, and the caller then drops tabs.
pub fn fit_tab_names(names: &[&str], extra: &[usize], room: usize) -> Vec<String> {
    let mut widths: Vec<usize> = names.iter().map(|n| n.width()).collect();
    let total = |widths: &[usize]| -> usize { widths.iter().zip(extra).map(|(w, e)| w + e).sum() };
    while total(&widths) > room {
        let longest = widths
            .iter()
            .enumerate()
            .filter(|(_, w)| **w > MIN_TAB_NAME)
            .max_by_key(|(i, w)| (**w, std::cmp::Reverse(*i)));
        let Some((i, _)) = longest else { break };
        widths[i] -= 1;
    }
    names
        .iter()
        .zip(&widths)
        .map(|(name, width)| truncate(name, *width))
        .collect()
}

/// One row of the sidebar's tree: a tab's own agent, or a child task hanging from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub agent: Agent,
    pub child: bool,
}

impl Row {
    /// Whether the row is a child task: one hanging from its tab's agent, or one whose parent
    /// is not listed (in another session an idle agent is not reported, so a child of an idle
    /// parent stands alone in its session).
    pub fn is_task(&self) -> bool {
        self.child || self.agent.floating == Some(true)
    }

    /// What the row is called: a tab's agent by its tab, a child task by its own topic.
    pub fn label(&self) -> &str {
        match (&self.agent.topic, self.is_task()) {
            (Some(topic), true) => topic,
            _ => &self.agent.tab,
        }
    }
}

/// The pane of the agent a child task hangs from, among the agents of one session: the agent
/// of its tab itself, when the tab has one. In the current session a child is an agent that
/// floats, and the tab's own agent is tiled. Other sessions do not say what floats: there the
/// tab's own agent is the one the tab is named after (the top bar names a tab after the topic
/// of its tiled agent), and the other agents of that tab hang from it.
fn parent_pane(agent: &Agent, session: &[Agent]) -> Option<u32> {
    let tab = session.iter().filter(|a| a.tab_id == agent.tab_id);
    match agent.floating {
        // Any agent of the tab that is not itself a child: in another session the tab's own
        // agent is not known to be tiled, only not to be a recorded child.
        Some(true) => tab
            .filter(|a| a.floating != Some(true))
            .map(|a| a.pane_id)
            .min(),
        Some(false) => None,
        None => {
            let names_tab = |a: &Agent| a.topic.as_deref() == Some(a.tab.as_str());
            if names_tab(agent) {
                return None;
            }
            tab.filter(|a| names_tab(a)).map(|a| a.pane_id).min()
        }
    }
}

/// One session's agents, already in row order, as a tree: each tab's agent followed by its
/// child tasks. A family goes where its most urgent member would go, so a child that needs you
/// brings its parent up with it.
fn nest(sorted: &[Agent]) -> Vec<Row> {
    let parents: Vec<Option<u32>> = sorted.iter().map(|a| parent_pane(a, sorted)).collect();
    let mut rows = vec![];
    let mut placed: Vec<u32> = vec![];
    for (agent, parent) in sorted.iter().zip(&parents) {
        let root = parent.unwrap_or(agent.pane_id);
        if placed.contains(&root) {
            continue;
        }
        placed.push(root);
        let family = sorted.iter().zip(&parents);
        for (member, _) in family
            .clone()
            .filter(|(a, p)| p.is_none() && a.pane_id == root)
        {
            rows.push(Row {
                agent: member.clone(),
                child: false,
            });
        }
        for (member, _) in family.filter(|(_, p)| **p == Some(root)) {
            rows.push(Row {
                agent: member.clone(),
                child: true,
            });
        }
    }
    rows
}

/// Agents grouped by session, for the sidebar's tree: the session with the most urgent agent
/// first (then the most recent change), and inside each session its agents in row order, each
/// tab's child tasks right under the tab's agent.
pub fn group_by_session(agents: &[Agent]) -> Vec<(String, Vec<Row>)> {
    let mut sorted = agents.to_vec();
    sort(&mut sorted);
    let mut groups: Vec<(String, Vec<Agent>)> = vec![];
    for agent in sorted {
        match groups
            .iter_mut()
            .find(|(session, _)| *session == agent.session)
        {
            Some((_, members)) => members.push(agent),
            None => groups.push((agent.session.clone(), vec![agent])),
        }
    }
    groups
        .into_iter()
        .map(|(session, members)| (session, nest(&members)))
        .collect()
}

/// Columns before a tab name in the tree: " ├─ ● ".
pub const BRANCH_COLS: usize = 6;
/// Columns a child task's row is indented by, under its tab's agent: " │  ├─ ● ".
pub const CHILD_INDENT_COLS: usize = 3;

/// One agent under its session in the tree, already cut to fit: the plugin adds the branch,
/// the icon and the colours.
///
/// ```text
///  ├─ ● api-gateway       ahora
/// ^^^^^^ branch and icon       ^ age right-aligned in its column, then a blank
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildLayout {
    /// Columns before the branch: CHILD_INDENT_COLS for a child task, else none.
    pub indent: usize,
    pub tab: String,
    /// Blanks between the tab name and the age, the gap included.
    pub pad: usize,
    pub age: String,
}

pub fn layout_child(
    tab: &str,
    age: &str,
    age_cols: usize,
    width: usize,
    child: bool,
) -> ChildLayout {
    let indent = if child { CHILD_INDENT_COLS } else { 0 };
    let room = width.saturating_sub(indent + BRANCH_COLS + GAP_COLS + age_cols + TRAIL_COLS);
    let tab = truncate(tab, room);
    let age = truncate(age, age_cols);
    let pad = room - tab.width() + GAP_COLS + age_cols - age.width();
    ChildLayout {
        indent,
        tab,
        pad,
        age,
    }
}

impl ChildLayout {
    /// Total width once drawn, from the branch to the trailing blank.
    pub fn width(&self) -> usize {
        self.indent + BRANCH_COLS + self.tab.width() + self.pad + self.age.width() + TRAIL_COLS
    }
}

/// The tab name an agent's pane title gives, or none.
///
/// Claude Code titles its pane with the session's name, which reads `project: topic` when
/// named with `/rename core: claude-usage` (or `core:claude-usage`, the space is optional),
/// sometimes after a status mark (`✳ `, a spinner). The tab takes the topic: the project is
/// already the Zellij session. A title without a topic (`Claude Code`), or whose part before
/// the colon is not one word (the command line that started Claude), gives none, and the tab
/// keeps its name.
pub fn tab_name_from_title(title: &str) -> Option<String> {
    let title = title.trim_start_matches(|c: char| !c.is_alphanumeric());
    let (project, topic) = title.split_once(':')?;
    if project.is_empty() || project.contains(char::is_whitespace) {
        return None;
    }
    let topic = topic.trim();
    (!topic.is_empty()).then(|| topic.to_owned())
}

/// The note in a state report, on one line: Claude Code reports `done: PR 432 verified`, or
/// only the message once Zellij has split the state off. A bare state (`done`, `working`)
/// says nothing and gives none.
pub fn status_note(text: &str) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let note = match text.split_once(": ") {
        Some((state, rest)) if State::from_program_state(state).is_some() => rest,
        _ => text.as_str(),
    };
    (!note.is_empty() && State::from_program_state(note).is_none()).then(|| note.to_owned())
}

/// A pane's title without what a program puts before it (Claude Code's `✳ `, a spinner).
pub fn clean_title(title: &str) -> String {
    title
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .trim_end()
        .to_owned()
}

/// A child task as `zj-task --child` recorded it in
/// `~/.cache/zellij-config/children/<session id>/<pane>.json`: its pane, the tab it floats
/// over, and its topic (the name without the project: `project-b: task 12: example`
/// gives `task 12: example`, which is also what Zellij shows as the pane's title).
/// Zellij says what floats only in the current session: in the others these tell the
/// sidebar which agents are child tasks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildRecord {
    pub pane: u32,
    pub tab_id: usize,
    pub topic: String,
}

impl ChildRecord {
    /// Whether this record is the agent in pane `pane` of tab `tab_id` titled `title`. Pane
    /// and tab ids repeat across sessions and the records carry no session name, so the
    /// title must match too.
    pub fn is(&self, pane: u32, tab_id: usize, title: &str) -> bool {
        self.pane == pane && self.tab_id == tab_id && clean_title(title) == self.topic
    }
}

/// Every record in `cat`'s output of the records, one JSON object after another; a record
/// that does not read is skipped.
pub fn parse_child_records(text: &str) -> Vec<ChildRecord> {
    serde_json::Deserializer::from_str(text)
        .into_iter::<serde_json::Value>()
        .map_while(Result::ok)
        .filter_map(|record| {
            let name = record["name"].as_str()?;
            let topic = name.split_once(": ").map_or(name, |(_, topic)| topic);
            Some(ChildRecord {
                pane: u32::try_from(record["pane"].as_u64()?).ok()?,
                tab_id: usize::try_from(record["parent_tab_id"].as_u64()?).ok()?,
                topic: clean_title(topic),
            })
        })
        .collect()
}

/// How much a line of KDL opens (+) or closes (-) braces, ignoring braces inside strings.
fn brace_depth_change(line: &str) -> i32 {
    let (mut in_string, mut escaped, mut depth) = (false, false, 0);
    for c in line.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if in_string => escaped = true,
            '"' => in_string = !in_string,
            '{' if !in_string => depth += 1,
            '}' if !in_string => depth -= 1,
            _ => {}
        }
    }
    depth
}

/// The `plugin location=...` block of the first plugin whose location contains `file`, as
/// KDL text, with the `size` of the pane around it (`36`, `"15%"`), from a layout dumped by
/// Zellij.
pub fn plugin_block(layout: &str, file: &str) -> Option<(String, Option<String>)> {
    let lines: Vec<&str> = layout.lines().collect();
    let start = lines.iter().position(|line| {
        line.trim_start().starts_with("plugin location=") && line.contains(file)
    })?;
    let mut depth = 0;
    let mut end = start;
    for (i, line) in lines.iter().enumerate().skip(start) {
        depth += brace_depth_change(line);
        end = i;
        if depth <= 0 {
            break;
        }
    }
    let size = lines[..start]
        .iter()
        .rev()
        .find(|line| line.trim_start().starts_with("pane"))
        .and_then(|line| {
            line.split_whitespace()
                .find_map(|word| word.strip_prefix("size="))
        })
        .map(str::to_owned);
    Some((lines[start..=end].join("\n"), size))
}

/// Writes a plugin block in KDL: `plugin location="url" { key "value" ... }`.
pub fn kdl_plugin(url: &str, configuration: &[(&str, &str)]) -> String {
    let quote = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
    let mut out = format!("plugin location=\"{}\"", quote(url));
    if !configuration.is_empty() {
        out.push_str(" {\n");
        for (key, value) in configuration {
            out.push_str(&format!("    {key} \"{}\"\n", quote(value)));
        }
        out.push('}');
    }
    out
}

/// The layout of a new tab with the same frame as an existing one: the agents sidebar on the
/// left, copied from `tab_layout` (one tab as Zellij dumps it) with its size and
/// configuration, and on the right the top bar (`bar`, a plugin block: a dump requested by the
/// bar leaves the bar itself out) above one empty terminal. The working folder is the tab's.
pub fn new_tab_layout(tab_layout: &str, bar: &str, bar_rows: usize) -> String {
    let cwd = tab_layout
        .lines()
        .find_map(|line| line.trim_start().strip_prefix("cwd ").map(str::to_owned));
    let right = format!(
        "pane split_direction=\"horizontal\" {{\npane size={bar_rows} borderless=true {{\n{bar}\n}}\npane\n}}"
    );
    let frame = match plugin_block(tab_layout, "agents-sidebar.wasm") {
        Some((sidebar, size)) => format!(
            "pane split_direction=\"vertical\" {{\npane size={} borderless=true {{\n{sidebar}\n}}\n{right}\n}}",
            size.unwrap_or_else(|| "36".to_owned())
        ),
        None => right,
    };
    let cwd = cwd.map(|c| format!("cwd {c}\n")).unwrap_or_default();
    format!("layout {{\n{cwd}tab {{\n{frame}\n}}\n}}\n")
}

/// One of Claude's usage limits: the share used, in percent, and when it resets (Unix seconds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    pub used: f64,
    pub resets_at: i64,
}

/// Claude's usage limits as a statusline script saved them, with when it saved them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub at: i64,
    pub five_hour: Option<Limit>,
    pub seven_day: Option<Limit>,
}

/// Reads the file a statusline script writes from Claude Code's statusline input:
/// `{"at": 1797175875, "rate_limits": {"five_hour": {"used_percentage": 61, "resets_at": …},
/// "seven_day": {…}}}`. Claude Code gives `rate_limits` only on subscription plans.
pub fn parse_usage(json: &str) -> Option<Usage> {
    let value: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    let limit = |key: &str| {
        let limit = &value["rate_limits"][key];
        Some(Limit {
            used: limit["used_percentage"].as_f64()?,
            resets_at: limit["resets_at"].as_i64()?,
        })
    };
    let usage = Usage {
        at: value["at"].as_i64().unwrap_or(0),
        five_hour: limit("five_hour"),
        seven_day: limit("seven_day"),
    };
    (usage.five_hour.is_some() || usage.seven_day.is_some()).then_some(usage)
}

/// Paid usage credits ("extra usage") this month, as a fetcher saved them from Claude's usage
/// endpoint, with when it saved them. Amounts in the currency's minor units (cents).
#[derive(Clone, Debug, PartialEq)]
pub struct ExtraUsage {
    pub at: i64,
    pub used: i64,
    /// What is left of the credits bought, as the fetcher counts it down; None until it is set.
    pub remaining: Option<i64>,
    pub currency: String,
    pub decimals: u32,
}

impl ExtraUsage {
    /// What is left to spend, never below zero: `€16.27`. None until the count is set.
    pub fn left_label(&self) -> Option<String> {
        let symbol = currency_symbol(&self.currency);
        self.remaining
            .map(|left| money(left.max(0), self.decimals, &symbol))
    }

    /// What was spent this month: `€44.21`.
    pub fn spent_label(&self) -> String {
        money(self.used, self.decimals, &currency_symbol(&self.currency))
    }
}

/// Reads the file the extra-usage fetcher writes: `{"at": 1797456909, "extra_usage":
/// {"is_enabled": true, "used_credits": 1372.0, "currency": "EUR", "decimal_places": 2, …},
/// "remaining": 1627}`, `extra_usage` as the endpoint gives it and `remaining` in minor units as
/// the fetcher counts it down. None while credits are off.
pub fn parse_extra_usage(json: &str) -> Option<ExtraUsage> {
    let value: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    let extra = &value["extra_usage"];
    if extra["is_enabled"].as_bool() != Some(true) {
        return None;
    }
    let minor = |key: &str| extra[key].as_f64().map(|v| v.round() as i64);
    Some(ExtraUsage {
        at: value["at"].as_i64().unwrap_or(0),
        used: minor("used_credits")?.max(0),
        remaining: value["remaining"].as_f64().map(|v| v.round() as i64),
        currency: extra["currency"].as_str().unwrap_or("").to_owned(),
        decimals: extra["decimal_places"].as_u64().unwrap_or(2).min(4) as u32,
    })
}

/// One row of where this week's Claude usage went: its share of the usage in percent, and the
/// tokens behind it. `input` is everything it read (new input plus cache writes and reads).
#[derive(Clone, Debug, PartialEq)]
pub struct Share {
    pub name: String,
    pub share: f64,
    pub input: u64,
    pub output: u64,
}

/// How much of the seven-day limit went today, against an even share of a seventh a day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Daily {
    /// Percent of the daily share used: 0 to well over 100, a pace and never a block.
    pub pct: f64,
    /// 1 to 7: which 24-hour slice of the limit's week this is.
    pub day: u32,
    /// The starting point is the first snapshot of the slice, not its start: it undercounts.
    pub partial: bool,
}

/// Where this week's Claude usage went, as `claude-usage --summary` writes it, with when.
#[derive(Clone, Debug, PartialEq)]
pub struct Breakdown {
    pub at: i64,
    pub daily: Option<Daily>,
    /// Claude models, family by family, the biggest share first: "opus", "sonnet"…
    pub models: Vec<Share>,
    /// Subagents and headless `claude -p` runs: they overlap the models.
    pub subagent: Share,
    pub headless: Share,
}

/// Reads the file: `{"at": 1797586234, "models": [{"name": "opus", "share": 63.8, "input":
/// 75836428, "output": 358756}, …], "subagent": {"share": 31.6, "input": …, "output": …},
/// "headless": {…}}`. None for anything else, or with no model listed.
pub fn parse_breakdown(json: &str) -> Option<Breakdown> {
    let value: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    let share = |name: &str, v: &serde_json::Value| Share {
        name: name.to_owned(),
        share: v["share"].as_f64().unwrap_or(0.0),
        input: v["input"].as_u64().unwrap_or(0),
        output: v["output"].as_u64().unwrap_or(0),
    };
    let models: Vec<Share> = value["models"]
        .as_array()?
        .iter()
        .filter_map(|m| Some(share(m["name"].as_str()?, m)))
        .collect();
    if models.is_empty() {
        return None;
    }
    let daily = value["daily"]["pct"].as_f64().map(|pct| Daily {
        pct,
        day: value["daily"]["day"].as_u64().unwrap_or(1).clamp(1, 7) as u32,
        partial: value["daily"]["partial"].as_bool().unwrap_or(false),
    });
    Some(Breakdown {
        at: value["at"].as_i64().unwrap_or(0),
        daily,
        models,
        subagent: share("subagents", &value["subagent"]),
        headless: share("auto jobs", &value["headless"]),
    })
}

/// A token count in four or five columns: `812`, `24k`, `9.9M`, `2.5G`.
pub fn tokens_label(n: u64) -> String {
    match n {
        n if n >= 10_000_000_000 => format!("{}G", n / 1_000_000_000),
        n if n >= 1_000_000_000 => format!("{:.1}G", n as f64 / 1e9),
        n if n >= 10_000_000 => format!("{}M", n / 1_000_000),
        n if n >= 1_000_000 => format!("{:.1}M", n as f64 / 1e6),
        n if n >= 1_000 => format!("{}k", n / 1_000),
        n => n.to_string(),
    }
}

/// The pay-as-you-go balance of an OpenRouter account, as a fetcher saved it from OpenRouter's
/// credits endpoint, with when it saved it. Amounts in US cents.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenRouterCredits {
    pub at: i64,
    pub total: i64,
    pub used: i64,
}

impl OpenRouterCredits {
    /// What is left to spend, in cents (never below zero).
    pub fn left(&self) -> i64 {
        (self.total - self.used).max(0)
    }

    /// What is left: `$9.78`.
    pub fn left_label(&self) -> String {
        money(self.left(), 2, "$")
    }

    /// What was spent in all: `$41.22`.
    pub fn spent_label(&self) -> String {
        money(self.used, 2, "$")
    }
}

/// Reads the file the fetcher writes: `{"at": 1797456909, "openrouter": {"total_credits": 40,
/// "total_usage": 30.22}}`, the two amounts in dollars as the endpoint gives them. None without
/// credits bought.
pub fn parse_openrouter(json: &str) -> Option<OpenRouterCredits> {
    let value: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    let credits = &value["openrouter"];
    let cents = |key: &str| credits[key].as_f64().map(|v| (v * 100.0).round() as i64);
    let total = cents("total_credits").filter(|&t| t > 0)?;
    Some(OpenRouterCredits {
        at: value["at"].as_i64().unwrap_or(0),
        total,
        used: cents("total_usage")?.max(0),
    })
}

/// The Perplexity Computer plan and credits, as a fetcher saved them, with when it saved them.
#[derive(Clone, Debug, PartialEq)]
pub struct PerplexityUsage {
    pub at: i64,
    pub plan: String,
    /// The plan's weekly allowance: percent used, and when it resets (unix seconds).
    pub week: Option<(f64, i64)>,
    pub credits: Option<PerplexityCredits>,
}

/// Credits on top of the plan: what is left, how many there were, and when they end.
#[derive(Clone, Debug, PartialEq)]
pub struct PerplexityCredits {
    pub left: i64,
    pub granted: i64,
    pub ends_at: Option<i64>,
}

/// Reads the file the fetcher writes: `{"at": 1798311811, "perplexity": {"plan": "pro",
/// "used_pct": 60, "resets_at": 1798912636, "credits": 1234.56, "granted": 2000,
/// "credits_end": 1800982800}}`. None with neither an allowance nor credits.
pub fn parse_perplexity(json: &str) -> Option<PerplexityUsage> {
    let value: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    let usage = &value["perplexity"];
    let week = usage["used_pct"].as_f64().zip(usage["resets_at"].as_i64());
    let credits = usage["credits"].as_f64().map(|left| {
        let left = left.max(0.0).floor() as i64;
        PerplexityCredits {
            left,
            granted: (usage["granted"].as_f64().unwrap_or(0.0) as i64).max(left),
            ends_at: usage["credits_end"].as_i64(),
        }
    });
    if week.is_none() && credits.is_none() {
        return None;
    }
    Some(PerplexityUsage {
        at: value["at"].as_i64().unwrap_or(0),
        plan: usage["plan"].as_str().unwrap_or("").to_owned(),
        week,
        credits,
    })
}

/// A whole number with its thousands set apart: `1,234`.
pub fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    if n < 0 {
        text.insert(0, '-');
    }
    text
}

/// A backup bucket's name, what is stored in it and the most it may hold, as a fetcher saved them,
/// with when it saved them. Sizes in bytes, counted in decimal gigabytes as storage providers bill.
#[derive(Clone, Debug, PartialEq)]
pub struct BackupBucket {
    pub at: i64,
    pub name: String,
    pub used: u64,
    pub cap: u64,
    /// The newest backup the bucket holds: when it was saved (unix seconds) and its snapshot id.
    pub last: Option<(i64, String)>,
}

impl BackupBucket {
    /// How full the bucket is, in percent (past 100 when the cap is exceeded).
    pub fn share(&self) -> f64 {
        self.used as f64 / self.cap as f64 * 100.0
    }

    /// The figures behind the bar: `10.3/10G`.
    pub fn detail(&self) -> String {
        // One decimal on what is stored, always: 10.3 against a cap of 10 must not read 10/10.
        format!(
            "{:.1}/{}G",
            self.used as f64 / 1e9,
            short_number(self.cap as f64 / 1e9)
        )
    }
}

/// Reads the file the fetcher writes: `{"at": 1797456909, "backup": {"bucket": "name",
/// "used_bytes": 10326306818, "cap_bytes": 10000000000, "last_at": 1796263403, "last_id":
/// "1a2bd37b"}}`. None without a name or a cap; no last backup when either of its two is missing.
pub fn parse_backup(json: &str) -> Option<BackupBucket> {
    let value: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    let backup = &value["backup"];
    Some(BackupBucket {
        at: value["at"].as_i64().unwrap_or(0),
        name: backup["bucket"]
            .as_str()
            .filter(|n| !n.is_empty())?
            .to_owned(),
        used: backup["used_bytes"].as_u64()?,
        cap: backup["cap_bytes"].as_u64().filter(|&c| c > 0)?,
        last: backup["last_at"]
            .as_i64()
            .zip(backup["last_id"].as_str().filter(|id| !id.is_empty()))
            .map(|(at, id)| (at, id.to_owned())),
    })
}

/// The backup copy kept on the workstation, as the same fetcher file reports it under "wsl": when
/// the last run succeeded, the id of its newest snapshot and the repository's size in bytes. The
/// last two are missing while the workstation was off when the fetcher looked.
#[derive(Clone, Debug, PartialEq)]
pub struct MirrorBackup {
    pub last_at: i64,
    pub id: Option<String>,
    pub size: Option<u64>,
}

/// Reads the "wsl" part of the fetcher's file: `{"wsl": {"last_at": 1797681875, "last_id":
/// "06405454", "size_bytes": 3100000000}}`. None without a last success time.
pub fn parse_mirror_backup(json: &str) -> Option<MirrorBackup> {
    let value: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    let wsl = &value["wsl"];
    Some(MirrorBackup {
        last_at: wsl["last_at"].as_i64()?,
        id: wsl["last_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned),
        size: wsl["size_bytes"].as_u64(),
    })
}

/// A size in bytes as decimal gigabytes with one decimal, `3.1G`, or megabytes under a gigabyte.
pub fn size_label(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1}G", bytes as f64 / 1e9)
    } else {
        format!("{:.0}M", bytes as f64 / 1e6)
    }
}

/// A moment as local month-day and time, `12-03 02:03`, so a date reads the same wherever the
/// sidebar runs. `utc_offset` in seconds.
pub fn short_stamp(at: i64, utc_offset: i64) -> String {
    let local = at + utc_offset;
    let seconds = local.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = local.div_euclid(86_400) + 719_468;
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    format!(
        "{month:02}-{day:02} {:02}:{:02}",
        seconds / 3600,
        seconds % 3600 / 60
    )
}

/// The sign for a currency code: `€` for EUR; the code itself, with a space, for one unknown.
fn currency_symbol(code: &str) -> String {
    match code {
        "EUR" => "€".to_owned(),
        "USD" => "$".to_owned(),
        "GBP" => "£".to_owned(),
        "" => String::new(),
        other => format!("{other} "),
    }
}

/// An amount given in minor units, with a decimal point, and no decimals when it is whole:
/// `€13.72`, `€20`.
fn money(minor: i64, decimals: u32, symbol: &str) -> String {
    let unit = 10_i64.pow(decimals);
    let (whole, cents) = (minor / unit, minor % unit);
    if cents == 0 || decimals == 0 {
        format!("{symbol}{whole}")
    } else {
        format!("{symbol}{whole}.{cents:0width$}", width = decimals as usize)
    }
}

/// How many of ten blocks a share fills: rounded, and at least one once anything is used.
pub fn filled_blocks(used: f64) -> usize {
    let blocks = ((used.clamp(0.0, 100.0) + 5.0) / 10.0).floor() as usize;
    if used > 0.0 {
        blocks.clamp(1, 10)
    } else {
        0
    }
}

/// Where an even pace puts the seven-day limit when day `day` (1 to 7) of its week begins: a
/// seventh for each day already over. `28.6` on day 3.
pub fn week_pace(day: u32) -> f64 {
    100.0 / 7.0 * f64::from(day.clamp(1, 7) - 1)
}

/// What the days already over left unspent, as a percentage of one day's share: the week at 24%
/// on day 3 is 4.6 points under its pace of 28.6, a third of a day (`32.0`). 0 when the week is
/// at or over its pace.
pub fn spare_share(week_used: f64, day: u32) -> f64 {
    (week_pace(day) - week_used).max(0.0) / (100.0 / 7.0) * 100.0
}

/// A UTC offset as `date +%z` prints it (`+0100`, `-0530`), in seconds.
pub fn parse_utc_offset(text: &str) -> Option<i64> {
    let text = text.trim();
    let (sign, digits) = match text.as_bytes().first()? {
        b'+' => (1, &text[1..]),
        b'-' => (-1, &text[1..]),
        _ => return None,
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours: i64 = digits[..2].parse().ok()?;
    let minutes: i64 = digits[2..].parse().ok()?;
    Some(sign * (hours * 3600 + minutes * 60))
}

/// When a limit resets, in local time: `18:00` within the next day, else with the weekday
/// (`07:00 Fri`); empty once it has passed. `days` starts on Sunday.
pub fn reset_label(resets_at: i64, now: i64, utc_offset: i64, days: &[String; 7]) -> String {
    if resets_at <= now {
        return String::new();
    }
    let local = resets_at + utc_offset;
    let seconds = local.rem_euclid(86_400);
    let time = format!("{:02}:{:02}", seconds / 3600, seconds % 3600 / 60);
    if resets_at - now < 86_400 {
        return time;
    }
    // 1 January 1970 was a Thursday.
    let weekday = (local.div_euclid(86_400) + 4).rem_euclid(7) as usize;
    format!("{time} {}", days[weekday])
}

/// How long until a limit resets, in hours and minutes (`2h 05m`, `45m`), so it reads the same
/// in any time zone; empty once it has passed. Rounds up: one second left still shows `1m`.
pub fn time_left(resets_at: i64, now: i64) -> String {
    if resets_at <= now {
        return String::new();
    }
    let minutes = (resets_at - now + 59) / 60;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m}m"),
        (h, m) => format!("{h}h {m:02}m"),
    }
}

/// Prints what [`parse_system`] reads, from /proc and df only: cheap enough to run every few
/// seconds on a busy machine. A file the kernel lacks (no PSI under WSL) only drops its line.
pub const SYSTEM_SCRIPT: &str =
    "nproc; cat /proc/loadavg /proc/meminfo /proc/pressure/memory /proc/pressure/io /proc/uptime; grep ^cpu /proc/stat; cat /proc/diskstats; df -Pk /";

/// Prints, when mneme's Argos is running, the epoch second its pass started, which
/// [`parse_argos`] reads; prints nothing otherwise. An Argos run has no tab, so this is the only
/// way to see it. The pass holds a flock on `run.lock` for its whole length and opens the file
/// for writing at the start, so the lock says it is running and the file's mtime says since
/// when. /proc/locks is read, not the lock tried: trying it could make a pass that starts at that
/// moment believe another one runs. `$1` is the lock file when it is not mneme's default.
pub const ARGOS_SCRIPT: &str = r#"f="${1:-/var/lib/mneme/argos/run.lock}"
[ -e "$f" ] && grep -q ":$(stat -c %i "$f") " /proc/locks 2>/dev/null && stat -c %Y "$f""#;

/// The second Argos's pass started, as [`ARGOS_SCRIPT`] prints it; none when it is not running.
pub fn parse_argos(text: &str) -> Option<u64> {
    text.trim().parse().ok().filter(|&secs| secs > 0)
}

/// How loaded the machine is, as [`SYSTEM_SCRIPT`] prints it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct System {
    /// The one-minute load average and the CPUs online.
    pub load: Option<(f64, u32)>,
    /// Memory in use (MemTotal minus MemAvailable, so the page cache counts as free) and
    /// MemTotal, in kB.
    pub ram: Option<(u64, u64)>,
    /// Swap in use and its size, in kB; none without swap.
    pub swap: Option<(u64, u64)>,
    /// The root filesystem: kB used, kB in all, and the share df reports used.
    pub disk: Option<(u64, u64, f64)>,
    /// The higher of memory's and IO's PSI `full avg10`: the share of the last ten seconds in
    /// which every task that wanted to run was waiting on memory (or on the disk). The most
    /// honest sign that the machine feels slow: it rises when it swaps, not when it is busy.
    pub stall: Option<f64>,
}

pub fn parse_system(text: &str) -> Option<System> {
    let mut system = System::default();
    let mut cpus = None;
    let mut load = None;
    let mut meminfo = BTreeMap::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if let [n] = fields[..] {
            cpus = cpus.or(n.parse::<u32>().ok().filter(|&n| n > 0));
        } else if fields.len() == 5 && fields[3].contains('/') {
            // /proc/loadavg: 1, 5 and 15 minutes, running/all tasks, last pid.
            load = load.or(fields[0].parse::<f64>().ok());
        } else if let Some(key) = fields.first().and_then(|k| k.strip_suffix(':')) {
            if let Some(kb) = fields.get(1).and_then(|v| v.parse::<u64>().ok()) {
                meminfo.insert(key, kb);
            }
        } else if fields.first() == Some(&"full") {
            let avg10 = fields
                .iter()
                .find_map(|f| f.strip_prefix("avg10="))
                .and_then(|v| v.parse::<f64>().ok());
            if let Some(avg10) = avg10 {
                system.stall = Some(system.stall.map_or(avg10, |s: f64| s.max(avg10)));
            }
        } else if fields.len() >= 6 && fields[fields.len() - 1] == "/" {
            // df -Pk: filesystem, size, used, available, capacity, mount point.
            let n = fields.len();
            let size = fields[n - 5].parse::<u64>().ok();
            let used = fields[n - 4].parse::<u64>().ok();
            let share = fields[n - 2]
                .strip_suffix('%')
                .and_then(|v| v.parse::<f64>().ok());
            if let (Some(size), Some(used), Some(share)) = (size, used, share) {
                system.disk = Some((used, size, share));
            }
        }
    }
    system.load = load.zip(cpus);
    if let (Some(&total), Some(&available)) = (meminfo.get("MemTotal"), meminfo.get("MemAvailable"))
    {
        system.ram = Some((total.saturating_sub(available), total));
    }
    if let (Some(&total), Some(&free)) = (meminfo.get("SwapTotal"), meminfo.get("SwapFree")) {
        if total > 0 {
            system.swap = Some((total.saturating_sub(free), total));
        }
    }
    (system != System::default()).then_some(system)
}

/// One bar of the machine's section: its label, the share it fills (load can pass 100%), and
/// the figures behind it.
#[derive(Clone, Debug, PartialEq)]
pub struct Meter {
    pub label: &'static str,
    pub share: f64,
    pub detail: String,
}

/// The machine's moment-by-moment figures behind the popup: per-CPU time and disk traffic. They
/// are counters since boot, so a rate needs two of them: see [`detail_rates`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    /// Seconds since boot when it was read (`/proc/uptime`).
    pub uptime: f64,
    /// Per CPU, in order: ticks spent busy and ticks in all.
    pub cpus: Vec<(u64, u64)>,
    /// 512-byte sectors read and written, summed over the whole disks (not their partitions).
    pub sectors: Option<(u64, u64)>,
    /// Per whole disk: milliseconds it has spent with a request in flight (`io_ticks`).
    pub busy: Vec<(String, u64)>,
}

/// Whether a `/proc/diskstats` name is a whole disk: `sda`, `vdb`, `xvdc`, `nvme0n1`, `mmcblk0`,
/// and not a partition of one (`sda1`, `nvme0n1p2`), a device-mapper volume, a loop or a zram.
fn is_whole_disk(name: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    if let Some(rest) = name.strip_prefix("nvme") {
        return rest
            .split_once('n')
            .is_some_and(|(controller, namespace)| digits(controller) && digits(namespace));
    }
    if let Some(rest) = name.strip_prefix("mmcblk") {
        return digits(rest);
    }
    ["sd", "vd", "xvd", "hd"].iter().any(|prefix| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_lowercase()))
    })
}

/// Reads [`SYSTEM_SCRIPT`]'s `/proc/uptime`, `cpuN` lines of `/proc/stat` and `/proc/diskstats`.
/// None without the uptime or any CPU line.
pub fn parse_detail(text: &str) -> Option<Detail> {
    let mut detail = Detail::default();
    let mut have_uptime = false;
    let mut sectors: Option<(u64, u64)> = None;
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let Some(&first) = fields.first() else {
            continue;
        };
        if let Some(index) = first.strip_prefix("cpu") {
            if !index.is_empty() && index.chars().all(|c| c.is_ascii_digit()) {
                // user nice system idle iowait irq softirq steal: guest time is inside user.
                let ticks: Vec<u64> = fields[1..]
                    .iter()
                    .take(8)
                    .filter_map(|f| f.parse().ok())
                    .collect();
                if ticks.len() >= 4 {
                    let total: u64 = ticks.iter().sum();
                    let idle = ticks[3] + ticks.get(4).copied().unwrap_or(0);
                    detail.cpus.push((total.saturating_sub(idle), total));
                }
            }
        } else if fields.len() == 2
            && fields
                .iter()
                .all(|f| f.contains('.') && f.parse::<f64>().is_ok())
        {
            detail.uptime = fields[0].parse().unwrap_or(0.0);
            have_uptime = true;
        } else if fields.len() >= 10
            && fields[0].parse::<u32>().is_ok()
            && fields[1].parse::<u32>().is_ok()
            && is_whole_disk(fields[2])
        {
            if let (Ok(read), Ok(written)) = (fields[5].parse::<u64>(), fields[9].parse::<u64>()) {
                let (r, w) = sectors.unwrap_or((0, 0));
                sectors = Some((r + read, w + written));
                if let Some(ticks) = fields.get(12).and_then(|t| t.parse::<u64>().ok()) {
                    detail.busy.push((fields[2].to_owned(), ticks));
                }
            }
        }
    }
    detail.sectors = sectors;
    (have_uptime && !detail.cpus.is_empty()).then_some(detail)
}

/// What changed between two [`Detail`] readings, per second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rates {
    /// Each CPU's busy share, in percent.
    pub cpus: Vec<f64>,
    /// Bytes read and written per second by the disks.
    pub disk: Option<(f64, f64)>,
    /// How much of the time the busiest disk had a request in flight, in percent: the `%util` of
    /// iostat. 100 means it never rested, not that its bandwidth is spent.
    pub busy: Option<f64>,
}

/// The rates between an earlier reading and a later one. None when they are under a fifth of a
/// second apart, or from different machines' worth of CPUs.
pub fn detail_rates(before: &Detail, now: &Detail) -> Option<Rates> {
    let seconds = now.uptime - before.uptime;
    if seconds < 0.2 || before.cpus.len() != now.cpus.len() {
        return None;
    }
    let cpus = before
        .cpus
        .iter()
        .zip(&now.cpus)
        .map(|(&(busy0, total0), &(busy1, total1))| {
            let total = total1.saturating_sub(total0);
            if total == 0 {
                0.0
            } else {
                (busy1.saturating_sub(busy0) as f64 / total as f64 * 100.0).clamp(0.0, 100.0)
            }
        })
        .collect();
    let disk = before.sectors.zip(now.sectors).map(|((r0, w0), (r1, w1))| {
        (
            r1.saturating_sub(r0) as f64 * 512.0 / seconds,
            w1.saturating_sub(w0) as f64 * 512.0 / seconds,
        )
    });
    let busy = before
        .busy
        .iter()
        .filter_map(|(name, ticks0)| {
            let ticks1 = now.busy.iter().find(|(n, _)| n == name)?.1;
            Some((ticks1.saturating_sub(*ticks0) as f64 / (seconds * 10.0)).clamp(0.0, 100.0))
        })
        .fold(None, |best: Option<f64>, v| {
            Some(best.map_or(v, |b| b.max(v)))
        });
    Some(Rates { cpus, disk, busy })
}

/// A transfer rate in decimal units: `0B/s`, `340k/s`, `1.2M/s`.
pub fn rate_label(bytes_per_second: f64) -> String {
    let b = bytes_per_second.max(0.0);
    if b >= 1e9 {
        format!("{}G/s", short_number(b / 1e9))
    } else if b >= 1e6 {
        format!("{}M/s", short_number(b / 1e6))
    } else if b >= 1e3 {
        format!("{:.0}k/s", b / 1e3)
    } else {
        format!("{b:.0}B/s")
    }
}

/// The bars to draw for the machine, in a fixed order: cpu (load against the CPUs), ram, swap
/// and disk; a figure the machine did not give is left out.
pub fn system_meters(system: &System) -> Vec<Meter> {
    let mut meters = vec![];
    if let Some((load, cpus)) = system.load {
        meters.push(Meter {
            label: "cpu",
            share: load / f64::from(cpus) * 100.0,
            detail: format!("{}/{cpus}", short_number(load)),
        });
    }
    for (label, figures) in [("ram", system.ram), ("swap", system.swap)] {
        if let Some((used, total)) = figures {
            meters.push(Meter {
                label,
                share: used as f64 / total as f64 * 100.0,
                detail: format!("{}/{}G", gib(used), gib(total)),
            });
        }
    }
    if let Some((used, size, share)) = system.disk {
        meters.push(Meter {
            label: "disk",
            share,
            detail: format!("{}/{}G", gib(used), gib(size)),
        });
    }
    meters
}

/// kB as GiB, short: one decimal under ten, none above.
fn gib(kb: u64) -> String {
    short_number(kb as f64 / 1_048_576.0)
}

fn short_number(n: f64) -> String {
    if n < 9.95 {
        format!("{n:.1}")
    } else {
        format!("{n:.0}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(session: &str, tab: &str, state: State, changed_ms: u64) -> Agent {
        Agent {
            session: session.into(),
            tab: tab.into(),
            tab_position: None,
            tab_id: 0,
            pane_id: 0,
            topic: None,
            floating: None,
            state,
            changed_ms,
            is_current_session: false,
            note: None,
        }
    }

    /// An agent of session "ACME": pane, tab id and name, its title's topic, floating or not.
    fn in_tab(pane: u32, tab: (usize, &str), topic: &str, floating: Option<bool>) -> Agent {
        Agent {
            tab_id: tab.0,
            pane_id: pane,
            topic: Some(topic.into()),
            floating,
            ..agent("ACME", tab.1, State::Idle, u64::from(pane))
        }
    }

    fn tree(agents: &[Agent]) -> Vec<String> {
        group_by_session(agents)
            .iter()
            .flat_map(|(_, rows)| rows)
            .map(|r| format!("{}{}", if r.child { "  " } else { "" }, r.label()))
            .collect()
    }

    #[test]
    fn child_tasks_hang_from_their_tabs_agent_by_their_own_names() {
        let director = (1, "director");
        let agents = [
            in_tab(7, director, "paridad OSS", Some(true)),
            in_tab(3, director, "director", Some(false)),
            in_tab(9, director, "runbook", Some(true)),
            in_tab(4, (2, "macundales"), "macundales", Some(false)),
        ];
        // Newest change first: 9, 7, 4, 3; the family goes where its first member falls.
        assert_eq!(
            tree(&agents),
            ["director", "  runbook", "  paridad OSS", "macundales"]
        );
    }

    #[test]
    fn a_child_whose_parent_is_not_listed_keeps_its_own_name() {
        // Another session's director is idle, so not reported: its children stand alone.
        let agents = [
            in_tab(13, (1, "director"), "134: CSV forecast", Some(true)),
            in_tab(6, (1, "director"), "runbook", Some(true)),
        ];
        assert_eq!(tree(&agents), ["134: CSV forecast", "runbook"]);
    }

    #[test]
    fn a_child_that_needs_you_brings_its_tab_up() {
        let mut child = in_tab(7, (1, "director"), "paridad OSS", Some(true));
        child.state = State::NeedsYou;
        child.changed_ms = 0;
        let agents = [
            in_tab(4, (2, "macundales"), "macundales", Some(false)),
            in_tab(3, (1, "director"), "director", Some(false)),
            child,
        ];
        assert_eq!(tree(&agents), ["director", "  paridad OSS", "macundales"]);
    }

    #[test]
    fn in_other_sessions_the_tab_is_named_after_its_own_agent() {
        let agents = [
            in_tab(7, (1, "director"), "paridad OSS", None),
            in_tab(3, (1, "director"), "director", None),
            in_tab(4, (2, "renamed by hand"), "macundales", None),
        ];
        assert_eq!(
            tree(&agents),
            ["director", "  paridad OSS", "renamed by hand"]
        );
    }

    #[test]
    fn in_other_sessions_recorded_children_hang_from_the_tabs_other_agent() {
        // ACME's director after a relay: its pane is titled with the command line, so no title
        // names the tab; the children are known from zj-task's records.
        let mut director = in_tab(9, (1, "director"), "", None);
        director.topic = None;
        let agents = [
            in_tab(10, (1, "director"), "task 12: example", Some(true)),
            in_tab(5, (1, "director"), "paridad OSS", Some(true)),
            director,
            in_tab(7, (2, "Tab #3"), "", None),
        ];
        assert_eq!(
            tree(&agents),
            ["director", "  task 12: example", "  paridad OSS", "Tab #3"]
        );
    }

    #[test]
    fn child_records_are_read_from_zj_task_files() {
        let text = r#"{
  "pane": 10,
  "name": "project-b: task 12: example",
  "parent_pane": 9,
  "parent_tab_id": 1,
  "folder": "/home/me/projects/repos/app",
  "card": null
}
{"pane": 6, "name": "core: prueba hijo", "parent_pane": 5, "parent_tab_id": 0}
{"name": "no pane"}
"#;
        let records = parse_child_records(text);
        assert_eq!(
            records,
            [
                ChildRecord {
                    pane: 10,
                    tab_id: 1,
                    topic: "task 12: example".into()
                },
                ChildRecord {
                    pane: 6,
                    tab_id: 0,
                    topic: "prueba hijo".into()
                },
            ]
        );
        assert!(records[0].is(10, 1, "task 12: example"));
        assert!(records[1].is(6, 0, "✳ prueba hijo"));
        // Same pane and tab in another session, another task.
        assert!(!records[1].is(6, 0, "core: job-hunting"));
        assert!(!records[1].is(6, 1, "prueba hijo"));
        assert_eq!(parse_child_records(""), []);
        assert_eq!(clean_title("⠋ runbook incidentes "), "runbook incidentes");
    }

    #[test]
    fn a_floating_agent_in_a_tab_with_no_agent_of_its_own_stands_alone_by_its_name() {
        let agents = [
            in_tab(7, (1, "bash"), "paridad OSS", Some(true)),
            in_tab(4, (2, "macundales"), "macundales", Some(false)),
        ];
        assert_eq!(tree(&agents), ["paridad OSS", "macundales"]);
    }

    #[test]
    fn children_fold_into_what_matters_most() {
        use State::*;
        assert_eq!(fold_state(&[]), None);
        assert_eq!(fold_state(&[Done, Working, Idle]), Some(Working));
        assert_eq!(fold_state(&[Working, NeedsYou, Failed]), Some(NeedsYou));
        assert_eq!(fold_state(&[Done, Failed]), Some(Failed));
        assert_eq!(fold_state(&[Idle, Idle]), Some(Done));
    }

    #[test]
    fn program_states_map_to_what_the_agent_needs() {
        assert_eq!(State::from_program_state("blocked"), Some(State::NeedsYou));
        assert_eq!(State::from_program_state("error"), Some(State::Failed));
        assert_eq!(State::from_program_state("working"), Some(State::Working));
        assert_eq!(State::from_program_state("done"), Some(State::Done));
        assert_eq!(State::from_program_state("idle"), Some(State::Idle));
        assert_eq!(State::from_program_state("clear"), None);
    }

    #[test]
    fn rows_put_what_needs_you_first_then_the_most_recent() {
        let mut rows = vec![
            agent("core", "old-idle", State::Idle, 1_000),
            agent("work", "busy", State::Working, 5_000),
            agent("core", "asks", State::NeedsYou, 2_000),
            agent("core", "new-idle", State::Idle, 9_000),
            agent("side", "asks-later", State::NeedsYou, 3_000),
        ];
        sort(&mut rows);
        let tabs: Vec<&str> = rows.iter().map(|a| a.tab.as_str()).collect();
        assert_eq!(tabs, ["asks-later", "asks", "busy", "new-idle", "old-idle"]);
    }

    #[test]
    fn ages_use_the_fewest_characters() {
        let now = 100_000_000;
        assert_eq!(age(now, now - 59_000, "now"), "now");
        assert_eq!(age(now, now - 60_000, "now"), "1m");
        assert_eq!(age(now, now - 3_599_000, "now"), "59m");
        assert_eq!(age(now, now - 3_600_000, "now"), "1h");
        assert_eq!(age(now, now - 86_400_000, "now"), "1d");
        assert_eq!(
            age(now, now + 5_000, "ahora"),
            "ahora",
            "a clock skew is not a negative age"
        );
    }

    #[test]
    fn truncation_ends_in_an_ellipsis_and_respects_wide_characters() {
        assert_eq!(truncate("web-frontend", 20), "web-frontend");
        assert_eq!(truncate("web-frontend", 6), "web-f…");
        assert_eq!(truncate("日本語タブ", 5), "日本…");
        assert_eq!(truncate("abc", 0), "");
    }

    #[test]
    fn a_row_fills_the_width_exactly_with_the_label_on_the_left() {
        for width in [30, 35, 38, 50] {
            let short = layout_row("core", "bash", "12m", 4, width);
            let long = layout_row("core", "web-frontend", "12m", 4, width);
            assert_eq!(short.width(), width, "width {width}");
            assert_eq!(long.width(), width, "width {width}");
            assert_eq!(short.left_pad, 0, "labels start in the same column");
            assert_eq!(long.left_pad, 0, "labels start in the same column");
        }
    }

    #[test]
    fn a_long_tab_is_cut_before_the_session() {
        let row = layout_row("client", "a-very-long-tab-name-for-testing", "3h", 4, 30);
        assert_eq!(row.session, "client");
        assert!(row.tab.ends_with('…'));
        assert_eq!(row.width(), 30);
    }

    #[test]
    fn the_age_is_right_aligned_in_its_own_columns() {
        let short = layout_row("core", "bash", "1m", 4, 35);
        let long = layout_row("core", "bash", "23h", 4, 35);
        assert_eq!(short.age_pad, long.age_pad + 1);
        assert_eq!(short.width(), long.width());
    }

    #[test]
    fn a_now_label_longer_than_an_age_is_never_cut() {
        let cols = age_columns("ahora");
        assert_eq!(cols, 5);
        let row = layout_row("core", "api-gateway", "ahora", cols, 36);
        assert_eq!(row.age, "ahora");
        assert_eq!(row.width(), 36);
        let row = layout_row("core", "api-gateway", "12m", cols, 36);
        assert_eq!(
            row.age_pad, 2,
            "shorter ages are right-aligned in the same column"
        );
    }

    #[test]
    fn the_label_never_touches_the_age() {
        // A label too long for the row is cut, and still leaves the gap before the age.
        let row = layout_row("recruiting", "a-long-tab-name", "ahora", 5, 30);
        let plain = plain(&row);
        assert_eq!(plain.width(), 30);
        assert!(row.tab.ends_with('…'));
        let label_end = plain.find('…').unwrap() + '…'.len_utf8();
        let before_age = &plain[label_end..plain.find("ahora").unwrap()];
        assert!(before_age.len() >= GAP_COLS, "gap was {:?}", before_age);
    }

    /// The row as plain text, the way the plugin draws it without colours.
    fn plain(row: &RowLayout) -> String {
        format!(
            " ● {}{}{}{}{}{}{}{} ",
            " ".repeat(row.left_pad),
            row.session,
            row.separator(),
            row.tab,
            " ".repeat(row.right_pad),
            " ".repeat(GAP_COLS),
            " ".repeat(row.age_pad),
            row.age
        )
    }
    #[test]
    fn tab_names_that_fit_are_left_alone() {
        let names = fit_tab_names(&["docs-portal", "bash"], &[5, 5], 40);
        assert_eq!(names, ["docs-portal", "bash"]);
    }

    #[test]
    fn the_longest_tab_name_is_cut_first() {
        // 11 + 4 + 2 * 5 = 25 columns wanted, 21 available: only the long name shrinks.
        let names = fit_tab_names(&["docs-portal", "bash"], &[5, 5], 21);
        assert_eq!(names, ["docs-p…", "bash"]);
        assert_eq!(names.iter().map(|n| text_width(n) + 5).sum::<usize>(), 21);
    }

    #[test]
    fn tab_names_are_never_cut_below_the_minimum() {
        let names = fit_tab_names(&["recruiting-prod", "analytics"], &[5, 5], 5);
        assert!(
            names.iter().all(|n| text_width(n) == MIN_TAB_NAME),
            "{names:?}"
        );
    }
    const BASH_TAB: &str = r#"layout {
    cwd "/home/me/projects"
    tab name="bash" focus=true hide_floating_panes=true {
        pane split_direction="vertical" {
            pane size=36 borderless=true {
                plugin location="file:/home/me/.local/share/zellij/plugins/agents-sidebar.wasm" {
                    host_label "Box | {braces}"
                    now_label "ahora"
                }
            }
            pane {
                pane command="claude" focus=true {
                    args "--resume"
                }
            }
        }
    }
}"#;

    #[test]
    fn a_plugin_block_is_copied_whole_with_its_pane_size() {
        let (block, size) = plugin_block(BASH_TAB, "agents-sidebar.wasm").unwrap();
        assert!(block.starts_with("                plugin location=\"file:"));
        assert!(block.contains("now_label \"ahora\""));
        assert!(block.trim_end().ends_with('}'));
        assert_eq!(
            block.lines().count(),
            4,
            "braces inside strings do not count"
        );
        assert_eq!(size.as_deref(), Some("36"));
        assert!(plugin_block(BASH_TAB, "missing.wasm").is_none());
    }

    #[test]
    fn a_new_tab_gets_the_same_frame_and_an_empty_terminal() {
        let bar = kdl_plugin("file:/p/top-bar.wasm", &[("failed_label", "falló")]);
        let layout = new_tab_layout(BASH_TAB, &bar, 2);
        assert!(
            layout.contains("pane size=2 borderless=true {"),
            "the bar keeps its rows"
        );
        assert!(layout.contains("cwd \"/home/me/projects\""));
        assert!(layout.contains("pane size=36 borderless=true {"));
        assert!(layout.contains("agents-sidebar.wasm"));
        assert!(layout.contains("failed_label \"falló\""));
        assert!(
            !layout.contains("claude"),
            "the tab's own panes are not copied"
        );
        let depth: i32 = layout.lines().map(brace_depth_change).sum();
        assert_eq!(depth, 0, "every block is closed: {layout}");
    }

    #[test]
    fn kdl_values_are_quoted_safely() {
        let block = kdl_plugin("file:/p/x.wasm", &[("label", "say \"hi\" \\ bye")]);
        assert!(block.contains(r#"label "say \"hi\" \\ bye""#), "{block}");
        assert_eq!(
            kdl_plugin("file:/p/x.wasm", &[]),
            r#"plugin location="file:/p/x.wasm""#
        );
    }
    #[test]
    fn sessions_are_grouped_with_the_most_urgent_first() {
        let groups = group_by_session(&[
            agent("core", "bash", State::Idle, 5),
            agent("work", "api", State::Working, 1),
            agent("core", "docs-portal", State::NeedsYou, 2),
            agent("core", "api-gateway", State::Working, 9),
        ]);
        let names: Vec<(&str, Vec<&str>)> = groups
            .iter()
            .map(|(s, rows)| (s.as_str(), rows.iter().map(Row::label).collect()))
            .collect();
        assert_eq!(
            names,
            [
                ("core", vec!["docs-portal", "api-gateway", "bash"]),
                ("work", vec!["api"])
            ]
        );
    }

    #[test]
    fn a_child_row_fills_the_width_and_keeps_its_age() {
        for (tab, age) in [
            ("bash", "ahora"),
            ("a-very-long-tab-name-for-the-tree", "12m"),
        ] {
            for child in [false, true] {
                let row = layout_child(tab, age, 5, 35, child);
                assert_eq!(row.width(), 35, "{tab}");
                assert_eq!(row.age, age);
                assert!(row.pad >= GAP_COLS);
            }
        }
        assert!(
            layout_child("a-very-long-tab-name-for-the-tree", "1m", 5, 35, false)
                .tab
                .ends_with('…')
        );
    }
    #[test]
    fn a_tab_is_named_after_the_topic_of_its_agent() {
        assert_eq!(
            tab_name_from_title("core: claude-usage").as_deref(),
            Some("claude-usage")
        );
        assert_eq!(
            tab_name_from_title("✳ core: api-gateway").as_deref(),
            Some("api-gateway")
        );
        assert_eq!(
            tab_name_from_title("⠂ acme: recruiting: prod").as_deref(),
            Some("recruiting: prod")
        );
        assert_eq!(tab_name_from_title("Claude Code"), None);
        assert_eq!(tab_name_from_title("core: "), None);
        assert_eq!(tab_name_from_title("core:"), None);
    }
    #[test]
    fn the_space_after_the_colon_is_optional() {
        assert_eq!(
            tab_name_from_title("acme:analytics").as_deref(),
            Some("analytics")
        );
        assert_eq!(
            tab_name_from_title("✳ globex:hours").as_deref(),
            Some("hours")
        );
    }
    #[test]
    fn a_command_line_with_a_colon_is_not_a_session_name() {
        // A pane titled with the command that started Claude (zj-task's director).
        let title = r#"bash -ic systemd-run --user --scope --description=claude:\ ACME:\ director -- claude -n ACME:\ director "$(cat x.md)"; exec bash"#;
        assert_eq!(tab_name_from_title(title), None);
        assert_eq!(tab_name_from_title(""), None);
    }
    fn days() -> [String; 7] {
        ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].map(String::from)
    }

    #[test]
    fn usage_is_read_from_the_statusline_file() {
        let json = r#"{"at":1797175875,"rate_limits":{"five_hour":{"used_percentage":61,"resets_at":1797181200},"seven_day":{"used_percentage":52.4,"resets_at":1797573600}}}"#;
        let usage = parse_usage(json).unwrap();
        assert_eq!(usage.at, 1797175875);
        assert_eq!(
            usage.five_hour,
            Some(Limit {
                used: 61.0,
                resets_at: 1797181200
            })
        );
        assert_eq!(usage.seven_day.unwrap().used, 52.4);
        assert_eq!(parse_usage(r#"{"at":1,"rate_limits":null}"#), None);
        assert_eq!(parse_usage(""), None);
    }

    #[test]
    fn extra_usage_is_read_from_the_fetcher_file() {
        let json = r#"{"at":1797456909,"extra_usage":{"is_enabled":true,"monthly_limit":null,"used_credits":4421.0,"currency":"EUR","decimal_places":2},"remaining":1627}"#;
        let extra = parse_extra_usage(json).unwrap();
        assert_eq!(extra.at, 1797456909);
        assert_eq!((extra.used, extra.remaining), (4421, Some(1627)));
        assert_eq!(extra.left_label().as_deref(), Some("€16.27"));
        assert_eq!(extra.spent_label(), "€44.21");
        // Spent past the credits bought reads as nothing left.
        let past = json.replace(r#""remaining":1627"#, r#""remaining":-40"#);
        assert_eq!(
            parse_extra_usage(&past).unwrap().left_label().as_deref(),
            Some("€0")
        );
        // The count not set yet: only what was spent.
        let unset = json.replace(r#","remaining":1627"#, r#","remaining":null"#);
        assert_eq!(parse_extra_usage(&unset).unwrap().left_label(), None);
        // Off, or no file: nothing to show.
        let off = json.replace(r#""is_enabled":true"#, r#""is_enabled":false"#);
        assert_eq!(parse_extra_usage(&off), None);
        assert_eq!(parse_extra_usage(""), None);
    }

    #[test]
    fn the_breakdown_reads_what_claude_usage_writes() {
        let json = r#"{"at":1797586234,"from":1797573600,"headless":{"input":2860848,"output":11307,"share":7.0},"models":[{"name":"opus","share":64.6,"input":75836428,"output":358756},{"name":"sonnet","share":34.6,"input":26916666,"output":127184}],"subagent":{"share":36.0,"input":39077025,"output":235824}}"#;
        let b = parse_breakdown(json).unwrap();
        assert_eq!(b.at, 1797586234);
        assert_eq!(b.daily, None);
        assert_eq!(b.models.len(), 2);
        let with_daily = json.replace(
            r#""subagent":"#,
            r#""daily":{"used":5.0,"budget":14.3,"pct":35.0,"day":1,"partial":false},"subagent":"#,
        );
        let d = parse_breakdown(&with_daily).unwrap().daily.unwrap();
        assert_eq!((d.pct, d.day, d.partial), (35.0, 1, false));
        assert_eq!(
            (
                b.models[0].name.as_str(),
                b.models[0].share,
                b.models[0].input,
                b.models[0].output
            ),
            ("opus", 64.6, 75836428, 358756)
        );
        assert_eq!(
            (b.subagent.name.as_str(), b.subagent.share),
            ("subagents", 36.0)
        );
        assert_eq!(
            (b.headless.name.as_str(), b.headless.output),
            ("auto jobs", 11307)
        );
        // Nothing to show without a model, or without a file.
        assert_eq!(parse_breakdown(r#"{"at":1,"models":[]}"#), None);
        assert_eq!(parse_breakdown(""), None);
    }

    #[test]
    fn token_counts_fit_in_a_few_columns() {
        let shown: Vec<String> = [
            812,
            24_000,
            9_900_000,
            2_500_000_000,
            75_836_428,
            31_000_000_000,
        ]
        .into_iter()
        .map(tokens_label)
        .collect();
        assert_eq!(shown, ["812", "24k", "9.9M", "2.5G", "75M", "31G"]);
    }

    #[test]
    fn a_backup_bucket_shows_its_name_use_and_cap() {
        let json = r#"{"at":1797456909,"backup":{"bucket":"offsite","used_bytes":10326306818,"cap_bytes":10000000000}}"#;
        let bucket = parse_backup(json).unwrap();
        assert_eq!(bucket.name, "offsite");
        assert_eq!(bucket.detail(), "10.3/10G");
        assert!(
            bucket.share() > 100.0,
            "a bucket past its cap reads over 100%"
        );
        let small = json.replace("10326306818", "2500000000");
        assert_eq!(parse_backup(&small).unwrap().detail(), "2.5/10G");
        assert_eq!(
            bucket.last, None,
            "a file without a last backup still reads"
        );
        let with_last = json.replace(
            "\"cap_bytes\":10000000000",
            "\"cap_bytes\":10000000000,\"last_at\":1796263403,\"last_id\":\"1a2bd37b\"",
        );
        assert_eq!(
            parse_backup(&with_last).unwrap().last,
            Some((1796263403, "1a2bd37b".to_owned()))
        );
        assert_eq!(parse_backup(&json.replace("10000000000", "0")), None);
        assert_eq!(parse_backup(&json.replace("offsite", "")), None);
        assert_eq!(parse_backup(""), None);
    }

    #[test]
    fn the_workstation_copy_reads_from_the_same_file() {
        let json =
            r#"{"at":1,"wsl":{"last_at":1797681875,"last_id":"06405454","size_bytes":3100000000}}"#;
        let copy = parse_mirror_backup(json).unwrap();
        assert_eq!(copy.last_at, 1797681875);
        assert_eq!(copy.id.as_deref(), Some("06405454"));
        assert_eq!(copy.size.map(size_label).as_deref(), Some("3.1G"));
        let off = r#"{"wsl":{"last_at":1797681875}}"#;
        let copy = parse_mirror_backup(off).unwrap();
        assert_eq!((copy.id, copy.size), (None, None));
        assert_eq!(parse_mirror_backup(r#"{"wsl":{}}"#), None);
        assert_eq!(parse_mirror_backup(r#"{"backup":{}}"#), None);
        assert_eq!(size_label(480_000_000), "480M");
    }

    const BEFORE: &str = "8
cpu  400 0 100 4000 50 0 0 0 0 0
cpu0 100 0 25 1000 10 0 0 0 0 0
cpu1 300 0 75 3000 40 0 0 0 0 0
 259       0 nvme0n1 100 0 2000 5 50 0 1000 7 0 500 0
 259       1 nvme0n1p1 90 0 1800 4 40 0 900 6 0 0 0
 253       0 dm-0 90 0 1800 4 40 0 900 6 0 0 0
   8       0 sda 10 0 400 1 5 0 200 1 0 100 0
1000.50 7000.25
";

    #[test]
    fn per_cpu_time_and_whole_disk_sectors_are_read() {
        let detail = parse_detail(BEFORE).unwrap();
        assert_eq!(detail.uptime, 1000.5);
        assert_eq!(detail.cpus, vec![(125, 1135), (375, 3415)]);
        // nvme0n1 and sda count; the partition and the device-mapper volume do not.
        assert_eq!(detail.sectors, Some((2400, 1200)));
        assert_eq!(
            detail.busy,
            vec![("nvme0n1".to_owned(), 500), ("sda".to_owned(), 100)]
        );
        assert_eq!(parse_detail("8\n"), None);
    }

    #[test]
    fn rates_come_from_two_readings() {
        let before = parse_detail(BEFORE).unwrap();
        let after = Detail {
            uptime: 1002.5,
            cpus: vec![(125 + 100, 1135 + 200), (375, 3415 + 200)],
            sectors: Some((2400 + 2000, 1200 + 1000)),
            busy: vec![("nvme0n1".to_owned(), 1500), ("sda".to_owned(), 150)],
        };
        let rates = detail_rates(&before, &after).unwrap();
        assert_eq!(rates.cpus, vec![50.0, 0.0]);
        assert_eq!(rates.disk, Some((512_000.0, 256_000.0)));
        // nvme0n1 was busy 1000 ms of 2000 ms; sda 50 ms. The busiest counts.
        assert_eq!(rates.busy, Some(50.0));
        assert_eq!(detail_rates(&before, &before), None, "no time between them");
        assert_eq!(rate_label(512_000.0), "512k/s");
        assert_eq!(rate_label(1_200_000.0), "1.2M/s");
        assert_eq!(rate_label(0.0), "0B/s");
    }

    #[test]
    fn a_moment_reads_as_local_month_day_and_time() {
        assert_eq!(short_stamp(1796263403, 0), "12-03 02:03");
        assert_eq!(short_stamp(1796263403, 3600), "12-03 03:03");
        assert_eq!(
            short_stamp(1796263403, -3 * 3600),
            "12-02 23:03",
            "the date goes back with the offset"
        );
        assert_eq!(short_stamp(951_782_400, 0), "02-29 00:00", "a leap day");
        assert_eq!(short_stamp(0, 0), "01-01 00:00");
    }

    #[test]
    fn perplexity_shows_the_week_and_the_credits() {
        let json = r#"{"at":1798311811,"perplexity":{"plan":"pro","used_pct":60,"resets_at":1798912636,"credits":1234.56,"granted":2000,"credits_end":1800982800}}"#;
        let usage = parse_perplexity(json).unwrap();
        assert_eq!(usage.plan, "pro");
        assert_eq!(usage.week, Some((60.0, 1_798_912_636)));
        let credits = usage.credits.unwrap();
        assert_eq!((credits.left, credits.granted), (1234, 2000));
        assert_eq!(credits.ends_at, Some(1_800_982_800));
        // A plan with no credits still shows its week; neither, or no file: nothing to show.
        let bare = r#"{"at":1,"perplexity":{"used_pct":5,"resets_at":9,"credits":null}}"#;
        assert_eq!(parse_perplexity(bare).unwrap().credits, None);
        assert_eq!(parse_perplexity(r#"{"at":1,"perplexity":{}}"#), None);
        assert_eq!(parse_perplexity(""), None);
    }

    #[test]
    fn thousands_are_set_apart() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(834), "834");
        assert_eq!(thousands(1234), "1,234");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn openrouter_credits_show_what_is_left() {
        let json =
            r#"{"at":1797456909,"openrouter":{"total_credits":40,"total_usage":30.22035433}}"#;
        let credits = parse_openrouter(json).unwrap();
        assert_eq!((credits.total, credits.used), (4000, 3022));
        assert_eq!(credits.left_label(), "$9.78");
        assert_eq!(credits.spent_label(), "$30.22");
        // Overspent reads as nothing left; no credits bought or no file: nothing to show.
        let over = json.replace("30.22035433", "41");
        assert_eq!(parse_openrouter(&over).unwrap().left_label(), "$0");
        assert_eq!(parse_openrouter(&json.replace("40,", "0,")), None);
        assert_eq!(parse_openrouter(""), None);
    }

    #[test]
    fn money_keeps_cents_only_when_there_are_some() {
        assert_eq!(money(1706, 2, "€"), "€17.06");
        assert_eq!(money(5, 2, "€"), "€0.05");
        assert_eq!(money(12000, 2, "€"), "€120");
        assert_eq!(money(42, 0, "¥"), "¥42");
        assert_eq!(currency_symbol("CHF"), "CHF ");
    }

    #[test]
    fn unspent_days_show_as_spare_share() {
        assert_eq!(week_pace(1), 0.0);
        assert_eq!(week_pace(3).round(), 29.0);
        assert_eq!(spare_share(24.0, 3).round(), 32.0);
        assert_eq!(spare_share(40.0, 3), 0.0);
        assert_eq!(spare_share(0.0, 1), 0.0);
    }

    #[test]
    fn ten_blocks_round_and_show_any_use() {
        assert_eq!(filled_blocks(0.0), 0);
        assert_eq!(filled_blocks(2.0), 1);
        assert_eq!(filled_blocks(61.0), 6);
        assert_eq!(filled_blocks(65.0), 7);
        assert_eq!(filled_blocks(100.0), 10);
        assert_eq!(filled_blocks(130.0), 10);
    }

    /// SYSTEM_SCRIPT's output on server (meminfo cut short), while it swapped.
    const SERVER: &str = "8
36.12 20.05 9.40 41/1406 235209
MemTotal:       16376112 kB
MemFree:          212044 kB
MemAvailable:    4579328 kB
Buffers:            2048 kB
SwapCached:       402012 kB
SwapTotal:       8187900 kB
SwapFree:        3255460 kB
some avg10=61.20 avg60=40.11 avg300=12.03 total=11971211438
full avg10=45.02 avg60=30.50 avg300=9.80 total=10164458268
some avg10=20.00 avg60=10.00 avg300=1.52 total=57181587492
full avg10=12.50 avg60=4.00 avg300=0.80 total=101644
Filesystem     1024-blocks      Used Available Capacity Mounted on
/dev/vda2        527319480 324565460 175894244      65% /
";

    #[test]
    fn the_machine_is_read_from_proc_and_df() {
        let system = parse_system(SERVER).unwrap();
        assert_eq!(system.load, Some((36.12, 8)));
        assert_eq!(system.ram, Some((16376112 - 4579328, 16376112)));
        assert_eq!(system.swap, Some((8187900 - 3255460, 8187900)));
        assert_eq!(system.disk, Some((324565460, 527319480, 65.0)));
        // The worse of memory's and IO's "full", never a "some" line.
        assert_eq!(system.stall, Some(45.02));
    }

    #[test]
    fn argos_runs_when_the_script_prints_a_start_second() {
        assert_eq!(parse_argos("1796743957\n"), Some(1_796_743_957));
        assert_eq!(parse_argos(""), None);
        assert_eq!(parse_argos("0"), None);
        assert_eq!(parse_argos("stat: cannot stat"), None);
    }

    #[test]
    fn a_missing_file_only_drops_its_figure() {
        // WSL: no PSI; a machine with no swap; nproc missing.
        let text = "0.50 0.40 0.30 1/200 999
MemTotal: 8000000 kB
MemAvailable: 6000000 kB
SwapTotal: 0 kB
SwapFree: 0 kB
Filesystem 1024-blocks Used Available Capacity Mounted on
/dev/sdc 1000000 250000 750000 25% /
";
        let system = parse_system(text).unwrap();
        assert_eq!(system.load, None);
        assert_eq!(system.ram, Some((2000000, 8000000)));
        assert_eq!(system.swap, None);
        assert_eq!(system.stall, None);
        assert_eq!(system.disk, Some((250000, 1000000, 25.0)));
        assert_eq!(parse_system(""), None);
        assert_eq!(parse_system("cat: /proc/nothing: No such file\n"), None);
    }

    #[test]
    fn meters_show_load_against_the_cpus_and_sizes_in_gib() {
        let meters = system_meters(&parse_system(SERVER).unwrap());
        let shown: Vec<(&str, String, String)> = meters
            .iter()
            .map(|m| (m.label, format!("{:.0}", m.share), m.detail.clone()))
            .collect();
        assert_eq!(
            shown,
            [
                ("cpu", "451".into(), "36/8".into()),
                ("ram", "72".into(), "11/16G".into()),
                ("swap", "60".into(), "4.7/7.8G".into()),
                ("disk", "65".into(), "310/503G".into()),
            ]
        );
        let calm = System {
            load: Some((2.6, 8)),
            ..System::default()
        };
        assert_eq!(system_meters(&calm)[0].detail, "2.6/8");
    }

    #[test]
    fn utc_offsets_are_read_like_date_prints_them() {
        assert_eq!(parse_utc_offset("+0100\n"), Some(3600));
        assert_eq!(parse_utc_offset("-0530"), Some(-19800));
        assert_eq!(parse_utc_offset("CET"), None);
    }

    #[test]
    fn a_reset_shows_the_hour_within_a_day_and_the_weekday_after() {
        // 2026-12-13 16:31 CET is 1797175860; resets at 18:00 CET and on Friday 07:00 CET.
        let now = 1797175860;
        assert_eq!(reset_label(1797181200, now, 3600, &days()), "18:00");
        assert_eq!(reset_label(1797573600, now, 3600, &days()), "07:00 Fri");
        assert_eq!(reset_label(now - 1, now, 3600, &days()), "");
    }

    #[test]
    fn a_status_note_drops_the_state_and_keeps_one_line() {
        assert_eq!(
            status_note("done: PR 432 verified;\n ready to merge").as_deref(),
            Some("PR 432 verified; ready to merge")
        );
        assert_eq!(
            status_note("esperan tu sí (P17)").as_deref(),
            Some("esperan tu sí (P17)")
        );
        assert_eq!(
            status_note("note: kept whole").as_deref(),
            Some("note: kept whole")
        );
        assert_eq!(status_note("done"), None);
        assert_eq!(status_note("working"), None);
        assert_eq!(status_note("  "), None);
    }

    #[test]
    fn time_left_is_hours_and_minutes_rounded_up() {
        let now = 1797175860;
        assert_eq!(time_left(now + 2 * 3600 + 5 * 60, now), "2h 05m");
        assert_eq!(time_left(now + 4 * 3600 + 59 * 60 + 1, now), "5h 00m");
        assert_eq!(time_left(now + 45 * 60, now), "45m");
        assert_eq!(time_left(now + 1, now), "1m");
        assert_eq!(time_left(now, now), "");
        assert_eq!(time_left(now - 1, now), "");
    }
}

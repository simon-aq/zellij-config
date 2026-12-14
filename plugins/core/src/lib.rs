//! What the agents sidebar shows, with no Zellij types: the state of each agent, the order of
//! the rows, how long ago each agent last changed, and how a row is laid out in a given width.
//! Kept apart from the plugin so it can be tested on the host with `cargo test -p agents-core`.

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
    /// The topic its pane's title gives (`core: claude-usage` gives `claude-usage`), if any.
    pub topic: Option<String>,
    /// Whether it floats over its tab (a child task, as `zj-task --child` opens them), when
    /// known: it is for the current session; Zellij does not say for the others.
    pub floating: Option<bool>,
    pub state: State,
    /// When the agent last reported or changed state, in milliseconds since the Unix epoch.
    pub changed_ms: u64,
    pub is_current_session: bool,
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
    /// What the row is called: a tab's agent by its tab, a child task by its own topic.
    pub fn label(&self) -> &str {
        match (&self.agent.topic, self.child) {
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
        Some(true) => tab
            .filter(|a| a.floating == Some(false))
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
/// named with `/rename core: claude-usage`, sometimes after a status mark (`✳ `, a spinner).
/// The tab takes the topic: the project is already the Zellij session. A title without a
/// topic (`Claude Code`) gives none, and the tab keeps its name.
pub fn tab_name_from_title(title: &str) -> Option<String> {
    let title = title.trim_start_matches(|c: char| !c.is_alphanumeric());
    let (_, topic) = title.split_once(": ")?;
    let topic = topic.trim();
    (!topic.is_empty()).then(|| topic.to_owned())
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

/// How many of ten blocks a share fills: rounded, and at least one once anything is used.
pub fn filled_blocks(used: f64) -> usize {
    let blocks = ((used.clamp(0.0, 100.0) + 5.0) / 10.0).floor() as usize;
    if used > 0.0 {
        blocks.clamp(1, 10)
    } else {
        0
    }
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
/// (`Fri 07:00`); empty once it has passed. `days` starts on Sunday.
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
    format!("{} {time}", days[weekday])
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
    fn a_floating_agent_in_a_tab_with_no_agent_of_its_own_stands_alone() {
        let agents = [
            in_tab(7, (1, "bash"), "paridad OSS", Some(true)),
            in_tab(4, (2, "macundales"), "macundales", Some(false)),
        ];
        assert_eq!(tree(&agents), ["bash", "macundales"]);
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
        let bar = kdl_plugin(
            "file:/p/top-bar.wasm",
            &[("needs_you_label", "te necesita")],
        );
        let layout = new_tab_layout(BASH_TAB, &bar, 2);
        assert!(
            layout.contains("pane size=2 borderless=true {"),
            "the bar keeps its rows"
        );
        assert!(layout.contains("cwd \"/home/me/projects\""));
        assert!(layout.contains("pane size=36 borderless=true {"));
        assert!(layout.contains("agents-sidebar.wasm"));
        assert!(layout.contains("needs_you_label \"te necesita\""));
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
    fn ten_blocks_round_and_show_any_use() {
        assert_eq!(filled_blocks(0.0), 0);
        assert_eq!(filled_blocks(2.0), 1);
        assert_eq!(filled_blocks(61.0), 6);
        assert_eq!(filled_blocks(65.0), 7);
        assert_eq!(filled_blocks(100.0), 10);
        assert_eq!(filled_blocks(130.0), 10);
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
        assert_eq!(reset_label(1797573600, now, 3600, &days()), "Fri 07:00");
        assert_eq!(reset_label(now - 1, now, 3600, &days()), "");
    }
}

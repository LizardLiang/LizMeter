//! The rules behind the Todos list that need no window: grouping, row order, the keyboard cursor,
//! the quick-menu item sets, the clipboard texts and the windowing of a long list.

use chrono::{Datelike, Duration, Local, NaiveDate};
use lizmeter_core::{Todo, TodoLabel, TodoProject, TodoState, TODO_PRIORITY_LABELS};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

pub const BAND_H: f32 = 34.0;
pub const ROW_H: f32 = 36.0;
/// The strip an empty, open group shows while a drag is in flight (`.emptyDrop`).
pub const DROP_H: f32 = 38.0;

pub struct Group {
    pub state: TodoState,
    pub items: Vec<Todo>,
}

/// Todos grouped by state, ordered by the state's position: the list's rendered order.
pub fn group_todos(todos: &[Todo], states: &[TodoState]) -> Vec<Group> {
    let mut by_state: HashMap<i64, Vec<Todo>> = HashMap::new();
    for t in todos {
        by_state.entry(t.state.id).or_default().push(t.clone());
    }
    let mut sorted: Vec<&TodoState> = states.iter().collect();
    sorted.sort_by_key(|s| s.position);
    sorted.into_iter().map(|s| Group { state: s.clone(), items: by_state.remove(&s.id).unwrap_or_default() }).collect()
}

/// Row order as shown, flattened across groups, skipping collapsed ones.
pub fn visible_ids(groups: &[Group], collapsed: &HashSet<i64>) -> Vec<i64> {
    groups.iter().filter(|g| !collapsed.contains(&g.state.id)).flat_map(|g| g.items.iter().map(|t| t.id)).collect()
}

/// The cursor after a step of `delta`: no cursor yet starts at the top (down) or the bottom (up).
pub fn move_focus(visible: &[i64], current: Option<i64>, delta: i32) -> Option<i64> {
    if visible.is_empty() {
        return None;
    }
    let at = current.and_then(|c| visible.iter().position(|&v| v == c));
    match at {
        None => Some(if delta > 0 { visible[0] } else { visible[visible.len() - 1] }),
        Some(i) => {
            let next = (i as i64 + delta as i64).clamp(0, visible.len() as i64 - 1) as usize;
            Some(visible[next])
        }
    }
}

/// The cursor can never point at a row that is not shown: a collapse, a filter or a delete drops it.
pub fn cursor_on_screen(focused: Option<i64>, visible: &[i64]) -> Option<i64> {
    focused.filter(|f| visible.contains(f))
}

// ---- The target of the item shortcuts ----

/// What can change which row the item shortcuts act on.
pub enum TargetInput<'a> {
    /// The pointer moved, or the wheel moved the list under it. `blocked` while a menu, a dialog or a drag holds the target.
    Pointer { under: Option<i64>, blocked: bool },
    Arrow { delta: i32, visible: &'a [i64] },
    /// Esc clears the selection first, and the target only when there is none.
    Escape { selection: bool },
    /// A write moved the target in the list and the menus have closed.
    Moved { on_screen: bool, under: Option<i64> },
}

/// The last input wins. Only Esc clears the target: a pointer or a move that finds no row leaves it where it is.
pub fn next_target(current: Option<i64>, input: TargetInput) -> Option<i64> {
    match input {
        TargetInput::Pointer { blocked: true, .. } => current,
        TargetInput::Pointer { under, .. } => under.or(current),
        TargetInput::Arrow { delta, visible } => move_focus(visible, current, delta).or(current),
        TargetInput::Escape { selection } => current.filter(|_| selection),
        TargetInput::Moved { on_screen: true, .. } => current,
        TargetInput::Moved { under, .. } => under.or(current),
    }
}

/// Records the pointer's position. A repeated event at the same spot is not a move.
pub fn pointer_moved<P: Copy + PartialEq>(last: &mut Option<P>, at: P) -> bool {
    last.replace(at) != Some(at)
}

/// Where the list sits in its viewport, as last painted.
#[derive(Clone, Copy)]
pub struct ListView {
    pub panel_w: f32,
    /// Where the rows start, in scroller content coordinates (inside the panel's border).
    pub panel_y: f32,
    pub vp_h: f32,
    pub scrolled: f32,
}

/// The todo whose row is under a point, `x` from the panel's left edge and `y` from the viewport's top.
pub fn row_in_view(layout: &FlatLayout, groups: &[Group], view: ListView, x: f32, y: f32) -> Option<i64> {
    if x < 0.0 || x >= view.panel_w || y < 0.0 || y >= view.vp_h {
        return None;
    }
    row_at(layout, groups, y + view.scrolled - view.panel_y)
}

/// The top of a todo's row from the top of the list; a collapsed or filtered-out todo has none.
pub fn row_place(layout: &FlatLayout, groups: &[Group], todo_id: i64) -> Option<f32> {
    layout.index_of_row(groups, todo_id).map(|i| layout.top_of(i))
}

/// Whether the middle of a todo's row is inside the viewport.
pub fn row_on_screen(layout: &FlatLayout, groups: &[Group], view: ListView, todo_id: i64) -> bool {
    row_place(layout, groups, todo_id).is_some_and(|top| {
        let middle = view.panel_y + top + ROW_H / 2.0 - view.scrolled;
        middle >= 0.0 && middle < view.vp_h
    })
}

/// A selection keeps only todos that still exist.
pub fn prune_selection(selected: &HashSet<i64>, todos: &[Todo]) -> HashSet<i64> {
    let live: HashSet<i64> = todos.iter().map(|t| t.id).collect();
    selected.iter().copied().filter(|id| live.contains(id)).collect()
}

/// A shift-click selects the run between the anchor and the clicked row, a plain click toggles.
pub fn select_range(visible: &[i64], anchor: i64, id: i64) -> Option<Vec<i64>> {
    let from = visible.iter().position(|&v| v == anchor)?;
    let to = visible.iter().position(|&v| v == id)?;
    Some(visible[from.min(to)..=from.max(to)].to_vec())
}

// ---- Windowing ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flat {
    Band(usize),
    Row(usize, usize),
    /// The "Drop here" strip of an empty group, present only during a drag.
    Drop(usize),
}

/// The list as one run of fixed-height items, so any scroll position maps to the items on screen.
pub struct FlatLayout {
    pub items: Vec<Flat>,
    offsets: Vec<f32>,
}

impl FlatLayout {
    pub fn new(groups: &[Group], collapsed: &HashSet<i64>, dragging: bool) -> Self {
        let mut items = vec![];
        for (gi, g) in groups.iter().enumerate() {
            items.push(Flat::Band(gi));
            if !collapsed.contains(&g.state.id) {
                for ri in 0..g.items.len() {
                    items.push(Flat::Row(gi, ri));
                }
                if dragging && g.items.is_empty() {
                    items.push(Flat::Drop(gi));
                }
            }
        }
        let mut offsets = Vec::with_capacity(items.len() + 1);
        let mut y = 0.0;
        offsets.push(y);
        for it in &items {
            y += match it {
                Flat::Band(_) => BAND_H,
                Flat::Row(..) => ROW_H,
                Flat::Drop(_) => DROP_H,
            };
            offsets.push(y);
        }
        Self { items, offsets }
    }

    pub fn height(&self) -> f32 {
        *self.offsets.last().unwrap_or(&0.0)
    }

    pub fn top_of(&self, index: usize) -> f32 {
        self.offsets[index]
    }

    /// The items that touch `[top, bottom)`, widened by `overscan` items each way.
    pub fn range(&self, top: f32, bottom: f32, overscan: usize) -> Range<usize> {
        let n = self.items.len();
        if n == 0 {
            return 0..0;
        }
        let first = self.offsets.partition_point(|&o| o <= top.max(0.0)).saturating_sub(1).min(n - 1);
        let last = self.offsets.partition_point(|&o| o < bottom).min(n);
        first.saturating_sub(overscan)..(last + overscan).min(n)
    }

    /// The vertical extent of group `gi`, band included: the whole group is the drop target.
    pub fn group_span(&self, gi: usize) -> Option<(f32, f32)> {
        let mut at = self.items.iter().enumerate().filter(|(_, it)| item_group(it) == gi).map(|(i, _)| i);
        let first = at.next()?;
        let last = at.last().unwrap_or(first);
        Some((self.offsets[first], self.offsets[last + 1]))
    }

    pub fn index_of_row(&self, groups: &[Group], todo_id: i64) -> Option<usize> {
        self.items.iter().position(|it| matches!(it, Flat::Row(g, r) if groups[*g].items[*r].id == todo_id))
    }
}

fn item_group(item: &Flat) -> usize {
    match *item {
        Flat::Band(g) | Flat::Row(g, _) | Flat::Drop(g) => g,
    }
}

/// The group under `y` (measured from the top of the list), or `None` outside it.
pub fn group_at(layout: &FlatLayout, y: f32) -> Option<usize> {
    item_at(layout, y).map(item_group)
}

/// The todo whose row is under `y` (measured from the top of the list); a band has none.
pub fn row_at(layout: &FlatLayout, groups: &[Group], y: f32) -> Option<i64> {
    match *item_at(layout, y)? {
        Flat::Row(g, r) => Some(groups[g].items[r].id),
        Flat::Band(_) | Flat::Drop(_) => None,
    }
}

fn item_at(layout: &FlatLayout, y: f32) -> Option<&Flat> {
    if y < 0.0 || y >= layout.height() {
        return None;
    }
    layout.items.get(layout.offsets.partition_point(|&o| o <= y).saturating_sub(1))
}

pub fn group_span(layout: &FlatLayout, gi: usize) -> Option<(f32, f32)> {
    layout.group_span(gi)
}

/// Which of `ids` change state when dropped on `target`. Rows already there are skipped, and so are
/// ids no longer in the list (deleted mid-drag), as `todosToMove` in `todoDrag.ts`.
pub fn todos_to_move(ids: &[i64], todos: &[Todo], target: i64) -> Vec<i64> {
    ids.iter().copied().filter(|id| todos.iter().any(|t| t.id == *id && t.state.id != target)).collect()
}

/// The scroll position that brings `[item_top, item_bottom)` into a viewport of `viewport_h` showing
/// from `scrolled`, moving no further than needed (`scrollIntoView({block: "nearest"})`).
pub fn scroll_nearest(scrolled: f32, viewport_h: f32, item_top: f32, item_bottom: f32) -> f32 {
    if item_top < scrolled {
        item_top
    } else if item_bottom > scrolled + viewport_h {
        item_bottom - viewport_h
    } else {
        scrolled
    }
}

// ---- Dates ----

pub fn today() -> NaiveDate {
    Local::now().date_naive()
}

pub fn iso(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

pub fn iso_plus_days(base: NaiveDate, days: i64) -> String {
    iso(base + Duration::days(days))
}

/// Well-formed is not enough: 2026-02-30 has the shape but is no day.
pub fn is_real_iso_date(value: &str) -> bool {
    let b = value.as_bytes();
    let shaped = b.len() == 10 && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() });
    shaped && NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
}

/// "Nov 9" in the system's own pattern; the date is read as a calendar day, with no zone shift.
pub fn format_day(iso_date: &str) -> String {
    match NaiveDate::parse_from_str(iso_date.get(..10).unwrap_or(iso_date), "%Y-%m-%d") {
        Ok(d) => crate::locale::month_day(d.year(), d.month(), d.day(), false),
        Err(_) => iso_date.to_string(),
    }
}

/// `toPlainSummary` (markdownPlain.ts): the notes as one line of plain text, at most `max_len`
/// UTF-16 units, ending in an ellipsis when cut. It is the row tooltip; an empty result means no tooltip.
pub fn plain_summary(md: &str, max_len: usize) -> String {
    let mut text = strip_fences(md);
    text = strip_inline(&text);
    text = text.replace('`', "");
    let lines: Vec<String> = text.split('\n').map(strip_line_markers).collect();
    let text = lines.join("\n");
    let text = text.replace("***", "").replace("___", "").replace("**", "").replace("__", "").replace("~~", "").replace(['*', '_'], "");
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let units: Vec<u16> = collapsed.encode_utf16().collect();
    if units.len() <= max_len {
        return collapsed;
    }
    let cut = String::from_utf16_lossy(&units[..max_len.saturating_sub(1)]);
    format!("{cut}\u{2026}")
}

/// A fenced block keeps its code and loses the fence and an opening language tag.
fn strip_fences(md: &str) -> String {
    let mut out = String::new();
    let mut rest = md;
    while let Some(start) = rest.find("```") {
        let after = &rest[start + 3..];
        let Some(end) = after.find("```") else { break };
        out.push_str(&rest[..start]);
        let inner = &after[..end];
        match inner.find('\n') {
            Some(nl) if inner[..nl].chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '+' || c == '-') => out.push_str(&inner[nl + 1..]),
            _ => out.push_str(inner),
        }
        rest = &after[end + 3..];
    }
    out.push_str(rest);
    out
}

fn strip_line_markers(line: &str) -> String {
    let mut l = line.trim_start().to_string();
    let rule = l.trim_end().len() >= 3 && ['-', '*', '_'].iter().any(|c| l.trim_end().chars().all(|x| x == *c));
    if rule {
        return String::new();
    }
    l = l.trim_start_matches('#').trim_start().to_string();
    while let Some(rest) = l.strip_prefix('>') {
        l = rest.trim_start().to_string();
    }
    let digits = l.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && l[digits..].starts_with(". ") {
        l = l[digits + 2..].trim_start().to_string();
    } else if ["- ", "* ", "+ "].iter().any(|m| l.starts_with(m)) {
        l = l[2..].trim_start().to_string();
    }
    l
}

/// Images become their alt text and links their label.
fn strip_inline(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let open = if c == '!' && chars.get(i + 1) == Some(&'[') { Some(i + 1) } else if c == '[' { Some(i) } else { None };
        if let Some(open) = open {
            if let Some(close) = chars[open..].iter().position(|&x| x == ']' || x == '\n').map(|p| p + open).filter(|&p| chars[p] == ']') {
                if chars.get(close + 1) == Some(&'(') {
                    if let Some(end) = chars[close + 1..].iter().position(|&x| x == ')' || x == '\n').map(|p| p + close + 1).filter(|&p| chars[p] == ')') {
                        out.extend(&chars[open + 1..close]);
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

pub fn is_overdue(todo: &Todo, today_iso: &str) -> bool {
    todo.due_date.as_deref().is_some_and(|d| !todo.state.is_completed && d < today_iso)
}

/// The date a row shows: the due date, else the day it was created.
pub fn row_date(todo: &Todo) -> &str {
    todo.due_date.as_deref().unwrap_or_else(|| todo.created_at.get(..10).unwrap_or(&todo.created_at))
}

// ---- Quick menus ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickKind {
    State,
    Priority,
    Due,
    Project,
    Label,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickItem {
    pub value: String,
    pub label: String,
    pub color: Option<String>,
    pub hint: Option<String>,
    pub current: bool,
}

impl QuickItem {
    fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self { value: value.into(), label: label.into(), color: None, hint: None, current: false }
    }
    fn color(mut self, c: &str) -> Self {
        self.color = Some(c.to_string());
        self
    }
    fn hint(mut self, h: impl Into<String>) -> Self {
        self.hint = Some(h.into());
        self
    }
    fn current(mut self, on: bool) -> Self {
        self.current = on;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accept {
    /// Only the listed rows can be picked.
    Nothing,
    /// A typed YYYY-MM-DD that no shortcut covers.
    Date,
    /// An unlisted name creates the project or label.
    NewName,
}

pub struct QuickConfig {
    pub heading: &'static str,
    pub placeholder: &'static str,
    pub items: Vec<QuickItem>,
    pub accept: Accept,
    /// Only the label menu: several can be toggled without reopening.
    pub multi: bool,
}

/// What a picked row does to the todo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickPick {
    State(i64),
    Priority(i64),
    Due(Option<String>),
    Project(Option<i64>),
    NewProject(String),
    ToggleLabel(i64),
    NewLabel(String),
}

pub fn quick_config(kind: QuickKind, todo: &Todo, states: &[TodoState], projects: &[TodoProject], labels: &[TodoLabel], today: NaiveDate) -> QuickConfig {
    match kind {
        QuickKind::State => QuickConfig {
            heading: "Move to state",
            placeholder: "Change state to...",
            items: states.iter().map(|s| QuickItem::new(s.id.to_string(), &s.label).color(&s.color).current(s.id == todo.state.id)).collect(),
            accept: Accept::Nothing,
            multi: false,
        },
        QuickKind::Priority => QuickConfig {
            heading: "Set priority",
            placeholder: "Set priority to...",
            items: TODO_PRIORITY_LABELS.iter().enumerate().map(|(v, l)| QuickItem::new(v.to_string(), *l).current(v as i64 == todo.priority)).collect(),
            accept: Accept::Nothing,
            multi: false,
        },
        QuickKind::Due => {
            let mut items: Vec<QuickItem> = [("Today", 0), ("Tomorrow", 1), ("Next week", 7)]
                .into_iter()
                .map(|(label, days)| {
                    let day = iso_plus_days(today, days);
                    let on = todo.due_date.as_deref() == Some(day.as_str());
                    QuickItem::new(day.clone(), label).hint(format_day(&day)).current(on)
                })
                .collect();
            items.push(QuickItem::new("", "No due date").current(todo.due_date.is_none()));
            QuickConfig { heading: "Set due date", placeholder: "Or type YYYY-MM-DD", items, accept: Accept::Date, multi: false }
        }
        QuickKind::Label => QuickConfig {
            heading: "Toggle labels",
            placeholder: "Filter, or name a new one",
            items: labels.iter().map(|l| QuickItem::new(l.id.to_string(), &l.name).color(&l.color).current(todo.labels.iter().any(|a| a.id == l.id))).collect(),
            accept: Accept::NewName,
            multi: true,
        },
        QuickKind::Project => {
            let mut items: Vec<QuickItem> = projects.iter().map(|p| QuickItem::new(p.id.to_string(), &p.name).color(&p.color).current(todo.project.as_ref().is_some_and(|c| c.id == p.id))).collect();
            items.push(QuickItem::new("", "No project").current(todo.project.is_none()));
            QuickConfig { heading: "Set project", placeholder: "Filter, or name a new one", items, accept: Accept::NewName, multi: false }
        }
    }
}

/// The item a typed query offers as its own row, if the menu takes one.
pub fn accept_query(accept: Accept, query: &str) -> Option<QuickItem> {
    match accept {
        Accept::Nothing => None,
        Accept::Date => is_real_iso_date(query).then(|| QuickItem::new(query, query).hint(format_day(query))),
        Accept::NewName => Some(QuickItem::new(format!("new:{query}"), format!("Create \"{query}\"")).hint("New")),
    }
}

/// The rows a menu shows for a query: the typed value first when no listed row has that label or value.
pub fn quick_rows(items: &[QuickItem], accept: Accept, query: &str) -> Vec<QuickItem> {
    let needle = query.trim().to_lowercase();
    let matches: Vec<QuickItem> = if needle.is_empty() { items.to_vec() } else { items.iter().filter(|i| i.label.to_lowercase().contains(&needle)).cloned().collect() };
    let trimmed = query.trim();
    let typed = if trimmed.is_empty() || matches.iter().any(|i| i.label.to_lowercase() == trimmed.to_lowercase() || i.value == trimmed) { None } else { accept_query(accept, trimmed) };
    typed.into_iter().chain(matches).collect()
}

/// Where the highlight starts: the current value, or the top in toggle mode.
pub fn initial_active(items: &[QuickItem], multi: bool) -> usize {
    if multi {
        0
    } else {
        items.iter().position(|i| i.current).unwrap_or(0)
    }
}

pub fn resolve_pick(kind: QuickKind, value: &str) -> Option<QuickPick> {
    Some(match kind {
        QuickKind::State => QuickPick::State(value.parse().ok()?),
        QuickKind::Priority => QuickPick::Priority(value.parse().ok()?),
        QuickKind::Due => QuickPick::Due((!value.is_empty()).then(|| value.to_string())),
        QuickKind::Project => match value.strip_prefix("new:") {
            Some(name) => QuickPick::NewProject(name.to_string()),
            None => QuickPick::Project(if value.is_empty() { None } else { Some(value.parse().ok()?) }),
        },
        QuickKind::Label => match value.strip_prefix("new:") {
            Some(name) => QuickPick::NewLabel(name.to_string()),
            None => QuickPick::ToggleLabel(value.parse().ok()?),
        },
    })
}

/// A label set with `label` added or removed, the rest left alone.
pub fn toggled_labels(todo: &Todo, label_id: i64) -> Vec<i64> {
    let current: Vec<i64> = todo.labels.iter().map(|l| l.id).collect();
    if current.contains(&label_id) {
        current.into_iter().filter(|&i| i != label_id).collect()
    } else {
        current.into_iter().chain([label_id]).collect()
    }
}

// ---- Clipboard ----

pub fn format_todo_id(id: i64) -> String {
    format!("#{id}")
}

/// Every run of whitespace that holds a line break becomes one space.
pub fn collapse_line_breaks(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.contains(['\n', '\r']) {
            out.push(' ');
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for ch in value.chars() {
        if ch.is_whitespace() {
            run.push(ch);
        } else {
            flush(&mut run, &mut out);
            out.push(ch);
        }
    }
    flush(&mut run, &mut out);
    out
}

fn has_unbalanced_fence(text: &str) -> bool {
    let fences = text
        .split(['\n', '\r'])
        .filter(|line| {
            let spaces = line.bytes().take_while(|&b| b == b' ').count();
            spaces <= 3 && line[spaces..].starts_with("```")
        })
        .count();
    fences % 2 != 0
}

pub struct ChildRef {
    pub id: i64,
    pub title: String,
    pub state_label: String,
    pub is_completed: bool,
}

/// The markdown "Copy agent prompt" puts on the clipboard.
pub fn format_agent_prompt(todo: &Todo, parent: Option<(i64, String)>, children: &[ChildRef]) -> String {
    let mut sections = vec![format!("# {}", collapse_line_breaks(&todo.title))];
    let notes = todo.notes.as_deref().map(str::trim).unwrap_or("");
    if !notes.is_empty() {
        sections.push(if has_unbalanced_fence(notes) { format!("{notes}\n```") } else { notes.to_string() });
    }
    if let Some((id, title)) = parent {
        sections.push(format!("## Parent\n{} {title}", format_todo_id(id)));
    }
    if !children.is_empty() {
        let rows: Vec<String> = children.iter().map(|c| format!("- [{}] {} {} ({})", if c.is_completed { "x" } else { " " }, format_todo_id(c.id), c.title, c.state_label)).collect();
        sections.push(format!("## Sub-issues\n{}", rows.join("\n")));
    }
    sections.push(
        [
            "---".to_string(),
            format!("This task is LizMeter todo {}. Re-read it with the lizmeter-todo MCP server:", format_todo_id(todo.id)),
            format!("`todo_list` with `id: {}`. List its sub-issues with `todo_list` and `parentId: {}`.", todo.id, todo.id),
            "Mark it done with `todo_complete`, or update it with `todo_update`.".to_string(),
        ]
        .join("\n"),
    );
    sections.join("\n\n")
}

/// The page width: `clamp(40rem, 78vw, 96rem)`.
pub fn page_max_width(window_w: f32) -> f32 {
    (window_w * 0.78).clamp(640.0, 1536.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lizmeter_core::TodoSource;

    #[test]
    fn the_plain_summary_matches_to_plain_summary() {
        let p = |s: &str| plain_summary(s, 200);
        assert_eq!(p("![screenshot](app-media://attachments/deadbeef.png)"), "screenshot");
        assert_eq!(p("before ![](app-media://attachments/deadbeef.png) after"), "before after");
        assert_eq!(p("see [the docs](https://example.com/docs) for more"), "see the docs for more");
        assert_eq!(p("**bold *italic* text** and _underline_ and ~~strike~~"), "bold italic text and underline and strike");
        assert_eq!(p("***bold italic***"), "bold italic");
        assert_eq!(p("before\n```js\nconst x = 1;\n```\nafter"), "before const x = 1; after");
        assert_eq!(p("run `bun run test` first"), "run bun run test first");
        assert_eq!(p("# Heading\n> a quote\n- item one\n1. item two"), "Heading a quote item one item two");
        assert_eq!(p("above\n---\nbelow"), "above below");
        assert_eq!(p("Line one\n\nLine two   \nLine three"), "Line one Line two Line three");
        assert_eq!(p("```code```\n# Heading"), "code Heading");
        assert_eq!(p("```py\n# comment\n- x\n```"), "comment x");
        assert_eq!(p("~5 items"), "~5 items");
        assert_eq!(p("  \n"), "");
        assert_eq!(plain_summary(&"a".repeat(10), 10), "a".repeat(10));
        assert_eq!(plain_summary(&"a".repeat(11), 10), format!("{}\u{2026}", "a".repeat(9)));
    }

    fn state(id: i64, position: i64, done: bool) -> TodoState {
        TodoState { id, label: format!("S{id}"), color: "#7aa2f7".into(), position, is_completed: done, is_default: id == 1, created_at: String::new() }
    }

    fn todo(id: i64, st: &TodoState) -> Todo {
        Todo {
            id,
            title: format!("Todo {id}"),
            notes: None,
            state: st.clone(),
            project: None,
            labels: vec![],
            milestone: None,
            priority: 0,
            start_date: None,
            due_date: None,
            source: TodoSource::User,
            source_label: None,
            parent_id: None,
            parent_title: None,
            child_count: 0,
            completed_child_count: 0,
            created_at: "2026-11-01T00:00:00.000Z".into(),
            completed_at: None,
        }
    }

    fn sample() -> (Vec<TodoState>, Vec<Todo>) {
        let states = vec![state(2, 1, true), state(1, 0, false)];
        let todos = vec![todo(10, &states[0]), todo(11, &states[1]), todo(12, &states[1])];
        (states, todos)
    }

    #[test]
    fn groups_follow_state_position_and_keep_empty_states() {
        let (mut states, todos) = sample();
        states.push(state(3, 2, false));
        let groups = group_todos(&todos, &states);
        assert_eq!(groups.iter().map(|g| g.state.id).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(groups[0].items.len(), 2);
        assert!(groups[2].items.is_empty());
    }

    #[test]
    fn collapsed_groups_leave_the_row_order() {
        let (states, todos) = sample();
        let groups = group_todos(&todos, &states);
        assert_eq!(visible_ids(&groups, &HashSet::new()), vec![11, 12, 10]);
        assert_eq!(visible_ids(&groups, &HashSet::from([1])), vec![10]);
    }

    #[test]
    fn the_cursor_reads_the_order_it_is_given_at_the_moment_of_the_key() {
        let before = [11, 12, 10];
        assert_eq!(move_focus(&before, None, 1), Some(11));
        assert_eq!(move_focus(&before, None, -1), Some(10));
        assert_eq!(move_focus(&before, Some(12), 1), Some(10));
        assert_eq!(move_focus(&before, Some(10), 1), Some(10));
        // A list that changed between two keys: the cursor row left, so a step starts over.
        let after = [20, 21];
        assert_eq!(move_focus(&after, Some(12), 1), Some(20));
        assert_eq!(move_focus(&[], Some(12), 1), None);
    }

    #[test]
    fn the_cursor_drops_when_its_row_is_hidden() {
        assert_eq!(cursor_on_screen(Some(5), &[1, 2]), None);
        assert_eq!(cursor_on_screen(Some(2), &[1, 2]), Some(2));
    }

    /// One group of 30 open todos (ids 1..=30, top to bottom) over an empty "done" group.
    fn long_list() -> (Vec<TodoState>, Vec<Todo>) {
        let states = vec![state(1, 0, false), state(2, 1, true)];
        let todos = (1..=30).map(|i| todo(i, &states[0])).collect();
        (states, todos)
    }

    /// A 400px viewport at the top of the list: rows 1..=10 are fully in it.
    const VIEW: ListView = ListView { panel_w: 600.0, panel_y: 0.0, vp_h: 400.0, scrolled: 0.0 };

    /// The middle of the `n`th row (from 0) of the first group, in viewport coordinates.
    fn mid(n: usize) -> f32 {
        BAND_H + n as f32 * ROW_H + ROW_H / 2.0
    }

    fn list(states: &[TodoState], todos: &[Todo]) -> (Vec<Group>, FlatLayout) {
        let groups = group_todos(todos, states);
        let layout = FlatLayout::new(&groups, &HashSet::new(), false);
        (groups, layout)
    }

    fn pointer(current: Option<i64>, under: Option<i64>, blocked: bool) -> Option<i64> {
        next_target(current, TargetInput::Pointer { under, blocked })
    }

    #[test]
    fn shortcut_on_a_hovered_row() {
        let (states, todos) = long_list();
        let (groups, layout) = list(&states, &todos);
        let under = row_in_view(&layout, &groups, VIEW, 100.0, mid(4));
        assert_eq!(under, Some(5));
        assert_eq!(pointer(Some(1), under, false), Some(5));
    }

    #[test]
    fn wheel_brings_a_new_row_under_the_mouse() {
        let (states, todos) = long_list();
        let (groups, layout) = list(&states, &todos);
        let before = pointer(None, row_in_view(&layout, &groups, VIEW, 100.0, mid(4)), false);
        let wheeled = ListView { scrolled: ROW_H, ..VIEW };
        let after = pointer(before, row_in_view(&layout, &groups, wheeled, 100.0, mid(4)), false);
        assert_eq!((before, after), (Some(5), Some(6)));
    }

    #[test]
    fn arrow_key_while_the_mouse_rests_on_a_row() {
        let visible = [1, 2, 3];
        let mut last = None;
        assert!(pointer_moved(&mut last, (100, 80)));
        let hovered = pointer(None, Some(1), false);
        let stepped = next_target(hovered, TargetInput::Arrow { delta: 1, visible: &visible });
        assert_eq!(stepped, Some(2));
        // The same position again is no move, so the pointer does not get a say.
        assert!(!pointer_moved(&mut last, (100, 80)));
        assert!(pointer_moved(&mut last, (101, 80)));
    }

    #[test]
    fn mouse_moves_to_the_toolbar() {
        let (states, todos) = long_list();
        let (groups, layout) = list(&states, &todos);
        // Above the first row, and left of the panel.
        for (x, y) in [(100.0, BAND_H - 1.0), (100.0, -1.0), (-1.0, mid(4)), (600.0, mid(4))] {
            let under = row_in_view(&layout, &groups, VIEW, x, y);
            assert_eq!(under, None, "({x}, {y})");
            assert_eq!(pointer(Some(5), under, false), Some(5));
        }
    }

    #[test]
    fn esc_then_a_mouse_move() {
        assert_eq!(next_target(Some(5), TargetInput::Escape { selection: true }), Some(5), "Esc takes the selection first");
        let cleared = next_target(Some(5), TargetInput::Escape { selection: false });
        assert_eq!(cleared, None);
        assert_eq!(pointer(cleared, Some(7), false), Some(7));
    }

    #[test]
    fn mouse_crosses_rows_with_a_menu_open() {
        assert_eq!(pointer(Some(5), Some(9), true), Some(5));
    }

    #[test]
    fn a_drag_holds_the_target() {
        let held = [Some(6), Some(9), None].into_iter().fold(Some(5), |t, under| pointer(t, under, true));
        assert_eq!(held, Some(5));
    }

    /// The target after todo `id` moved to the "done" group with the pointer resting on the `n`th row.
    fn after_done(id: i64, view: ListView, n: usize) -> (Option<i64>, Option<f32>, Option<f32>) {
        let (states, mut todos) = long_list();
        let (groups, layout) = list(&states, &todos);
        let before = row_place(&layout, &groups, id);
        todos.iter_mut().find(|t| t.id == id).unwrap().state = states[1].clone();
        let (groups, layout) = list(&states, &todos);
        let under = row_in_view(&layout, &groups, view, 100.0, mid(n));
        let on_screen = row_on_screen(&layout, &groups, view, id);
        (next_target(Some(id), TargetInput::Moved { on_screen, under }), before, row_place(&layout, &groups, id))
    }

    #[test]
    fn moved_todo_is_still_visible() {
        // A viewport tall enough for the whole list: the todo moves to the foot of it and stays in sight.
        let (target, before, after) = after_done(5, ListView { vp_h: 2000.0, ..VIEW }, 4);
        assert_ne!(before, after, "the todo did move");
        assert_eq!(target, Some(5));
    }

    #[test]
    fn moved_todo_is_off_screen() {
        // Todo 6 takes the place of todo 5 under the still pointer.
        assert_eq!(after_done(5, VIEW, 4).0, Some(6));
        // No row under the pointer (it is on the band): the target stays as it was.
        let (states, todos) = long_list();
        let (groups, layout) = list(&states, &todos);
        let under = row_in_view(&layout, &groups, VIEW, 100.0, 1.0);
        assert_eq!(next_target(Some(25), TargetInput::Moved { on_screen: row_on_screen(&layout, &groups, VIEW, 25), under }), Some(25));
        // A collapsed group or a filter has already dropped the target; the row under the pointer takes over.
        let folded = FlatLayout::new(&groups, &HashSet::from([1]), false);
        assert!(!row_on_screen(&folded, &groups, VIEW, 5));
        assert_eq!(next_target(None, TargetInput::Moved { on_screen: false, under: Some(9) }), Some(9));
    }

    #[test]
    fn a_row_counts_as_on_screen_while_its_middle_is_inside() {
        let (states, todos) = long_list();
        let (groups, layout) = list(&states, &todos);
        let top_row = |scrolled| row_on_screen(&layout, &groups, ListView { scrolled, ..VIEW }, 1);
        assert!(top_row(mid(0)));
        assert!(!top_row(mid(0) + 1.0));
        let bottom_row = |vp_h| row_on_screen(&layout, &groups, ListView { vp_h, ..VIEW }, 5);
        assert!(bottom_row(mid(4) + 1.0));
        assert!(!bottom_row(mid(4)));
    }

    #[test]
    fn the_row_boundary_counts_the_panel_border_once() {
        let (states, todos) = long_list();
        let (groups, layout) = list(&states, &todos);
        let view = ListView { panel_y: 100.0, ..VIEW };
        let at = |y| row_in_view(&layout, &groups, view, 100.0, y);
        assert_eq!(at(100.0 + BAND_H + ROW_H - 0.5), Some(1));
        assert_eq!(at(100.0 + BAND_H + ROW_H), Some(2));
    }

    #[test]
    fn a_shift_range_runs_both_ways() {
        let v = [1, 2, 3, 4, 5];
        assert_eq!(select_range(&v, 2, 4), Some(vec![2, 3, 4]));
        assert_eq!(select_range(&v, 4, 2), Some(vec![2, 3, 4]));
        assert_eq!(select_range(&v, 9, 2), None);
    }

    #[test]
    fn a_long_list_windows_to_the_rows_on_screen() {
        let st = state(1, 0, false);
        let todos: Vec<Todo> = (0..50_000).map(|i| todo(i, &st)).collect();
        let groups = group_todos(&todos, std::slice::from_ref(&st));
        let layout = FlatLayout::new(&groups, &HashSet::new(), false);
        assert_eq!(layout.items.len(), 50_001);
        assert!((layout.height() - (BAND_H + 50_000.0 * ROW_H)).abs() < 1.0);
        let r = layout.range(0.0, 800.0, 0);
        assert_eq!(r.start, 0);
        assert!(r.len() < 30);
        let mid = layout.range(900_000.0, 900_800.0, 4);
        assert!(mid.len() < 40);
        assert!(layout.top_of(mid.start) <= 900_000.0);
        assert!(layout.top_of(mid.end - 1) + ROW_H >= 900_800.0);
        assert_eq!(layout.range(layout.height() + 10_000.0, layout.height() + 11_000.0, 0).end, layout.items.len());
    }

    #[test]
    fn a_drop_moves_only_rows_that_change_state_and_skips_unknown_ids() {
        let (_, todos) = sample();
        // 10 is in state 2, 11 and 12 in state 1, 99 was deleted mid-drag.
        assert_eq!(todos_to_move(&[10, 11, 12, 99], &todos, 1), vec![10]);
        assert_eq!(todos_to_move(&[11, 12], &todos, 1), Vec::<i64>::new());
        assert_eq!(todos_to_move(&[11, 12], &todos, 2), vec![11, 12]);
    }

    #[test]
    fn the_pointer_resolves_to_the_group_under_it_band_included() {
        let (mut states, todos) = sample();
        states.push(state(3, 2, false));
        let groups = group_todos(&todos, &states);
        // Groups: [1: band + 2 rows], [2: band + 1 row], [3: band, empty].
        let layout = FlatLayout::new(&groups, &HashSet::new(), true);
        let g1 = BAND_H + 2.0 * ROW_H;
        let g2 = BAND_H + ROW_H;
        assert_eq!(group_at(&layout, 0.0), Some(0));
        assert_eq!(group_at(&layout, g1 - 1.0), Some(0));
        assert_eq!(group_at(&layout, g1), Some(1));
        assert_eq!(group_at(&layout, g1 + g2 + 5.0), Some(2));
        assert_eq!(group_at(&layout, layout.height() + 1.0), None);
        assert_eq!(group_at(&layout, -1.0), None);
        assert_eq!(group_span(&layout, 1), Some((g1, g1 + g2)));
    }

    #[test]
    fn the_pointer_finds_the_row_under_it() {
        let (states, todos) = sample();
        let groups = group_todos(&todos, &states);
        let layout = FlatLayout::new(&groups, &HashSet::new(), false);
        let first = |y| row_at(&layout, &groups, y);
        assert_eq!(first(BAND_H - 1.0), None, "a band is not a row");
        assert_eq!(first(BAND_H), Some(groups[0].items[0].id));
        assert_eq!(first(BAND_H + ROW_H - 0.5), Some(groups[0].items[0].id));
        assert_eq!(first(BAND_H + ROW_H), Some(groups[0].items[1].id));
        assert_eq!(first(-1.0), None);
        assert_eq!(first(layout.height()), None);
    }

    #[test]
    fn an_empty_group_gets_a_drop_strip_only_while_dragging() {
        let (mut states, todos) = sample();
        states.push(state(3, 2, false));
        let groups = group_todos(&todos, &states);
        let idle = FlatLayout::new(&groups, &HashSet::new(), false);
        let dragging = FlatLayout::new(&groups, &HashSet::new(), true);
        assert_eq!(dragging.items.last(), Some(&Flat::Drop(2)));
        assert!(idle.items.iter().all(|i| !matches!(i, Flat::Drop(_))));
        assert_eq!(dragging.height() - idle.height(), DROP_H);
        // A collapsed empty group keeps only its band.
        let collapsed = FlatLayout::new(&groups, &HashSet::from([3]), true);
        assert!(collapsed.items.iter().all(|i| !matches!(i, Flat::Drop(_))));
    }

    #[test]
    fn a_collapsed_group_has_only_its_band() {
        let (states, todos) = sample();
        let groups = group_todos(&todos, &states);
        let layout = FlatLayout::new(&groups, &HashSet::from([1]), false);
        assert_eq!(layout.items, vec![Flat::Band(0), Flat::Band(1), Flat::Row(1, 0)]);
        assert_eq!(layout.index_of_row(&groups, 10), Some(2));
        assert_eq!(layout.index_of_row(&groups, 11), None);
    }

    #[test]
    fn scrolling_to_a_row_moves_no_further_than_needed() {
        assert_eq!(scroll_nearest(100.0, 400.0, 150.0, 186.0), 100.0);
        assert_eq!(scroll_nearest(100.0, 400.0, 60.0, 96.0), 60.0);
        assert_eq!(scroll_nearest(100.0, 400.0, 480.0, 516.0), 116.0);
    }

    #[test]
    fn typed_dates_must_be_real_days() {
        assert!(is_real_iso_date("2026-02-28"));
        assert!(!is_real_iso_date("2026-02-30"));
        assert!(!is_real_iso_date("2026-2-3"));
        assert!(!is_real_iso_date("tomorrow"));
    }

    #[test]
    fn due_menu_offers_three_shortcuts_a_clear_row_and_a_typed_date() {
        let (states, todos) = sample();
        let today = NaiveDate::from_ymd_opt(2026, 11, 9).unwrap();
        let cfg = quick_config(QuickKind::Due, &todos[0], &states, &[], &[], today);
        let values: Vec<&str> = cfg.items.iter().map(|i| i.value.as_str()).collect();
        assert_eq!(values, vec!["2026-11-09", "2026-11-10", "2026-11-16", ""]);
        assert!(cfg.items[3].current);
        let rows = quick_rows(&cfg.items, cfg.accept, "2026-12-24");
        assert_eq!(rows[0].value, "2026-12-24");
        assert!(quick_rows(&cfg.items, cfg.accept, "2026-12-34").is_empty());
        let today_rows = quick_rows(&cfg.items, cfg.accept, "2026-11-09");
        assert_eq!(today_rows.len(), 1, "a date a shortcut already covers is not offered twice");
        assert_eq!(resolve_pick(QuickKind::Due, ""), Some(QuickPick::Due(None)));
        assert_eq!(resolve_pick(QuickKind::Due, "2026-12-24"), Some(QuickPick::Due(Some("2026-12-24".into()))));
    }

    #[test]
    fn an_unlisted_name_creates_a_label_and_a_listed_one_does_not() {
        let (states, todos) = sample();
        let labels = vec![TodoLabel { id: 7, name: "Bug".into(), color: "#f7768e".into(), created_at: String::new() }];
        let today = NaiveDate::from_ymd_opt(2026, 11, 9).unwrap();
        let cfg = quick_config(QuickKind::Label, &todos[0], &states, &[], &labels, today);
        assert!(cfg.multi);
        assert_eq!(quick_rows(&cfg.items, cfg.accept, "bug").len(), 1);
        let rows = quick_rows(&cfg.items, cfg.accept, "chore");
        assert_eq!(rows[0].value, "new:chore");
        assert_eq!(resolve_pick(QuickKind::Label, "new:chore"), Some(QuickPick::NewLabel("chore".into())));
        assert_eq!(resolve_pick(QuickKind::Label, "7"), Some(QuickPick::ToggleLabel(7)));
    }

    #[test]
    fn the_highlight_starts_on_the_current_value_except_in_toggle_mode() {
        let (states, todos) = sample();
        let today = NaiveDate::from_ymd_opt(2026, 11, 9).unwrap();
        let cfg = quick_config(QuickKind::State, &todos[1], &states, &[], &[], today);
        assert_eq!(initial_active(&cfg.items, false), 1);
        assert_eq!(initial_active(&cfg.items, true), 0);
    }

    #[test]
    fn toggling_a_label_keeps_the_others() {
        let st = state(1, 0, false);
        let mut t = todo(1, &st);
        t.labels = vec![TodoLabel { id: 1, name: "a".into(), color: "#fff".into(), created_at: String::new() }, TodoLabel { id: 2, name: "b".into(), color: "#fff".into(), created_at: String::new() }];
        assert_eq!(toggled_labels(&t, 1), vec![2]);
        assert_eq!(toggled_labels(&t, 3), vec![1, 2, 3]);
    }

    #[test]
    fn overdue_needs_an_open_state_and_a_past_day() {
        let (states, mut todos) = sample();
        todos[1].due_date = Some("2026-11-01".into());
        assert!(is_overdue(&todos[1], "2026-11-09"));
        assert!(!is_overdue(&todos[1], "2026-11-01"));
        todos[0].due_date = Some("2026-11-01".into());
        assert!(!is_overdue(&todos[0], "2026-11-09"), "a completed state is never overdue");
        let _ = states;
        assert_eq!(row_date(&todos[2]), "2026-11-01");
    }

    #[test]
    fn line_breaks_collapse_to_one_space() {
        assert_eq!(collapse_line_breaks("a \r\n\n  b\tc"), "a b\tc");
        assert_eq!(collapse_line_breaks("one  two"), "one  two");
    }

    #[test]
    fn the_agent_prompt_matches_the_electron_text() {
        let st = state(1, 0, false);
        let mut t = todo(42, &st);
        t.title = "Fix\nlogin".into();
        t.notes = Some("  Steps:\n```js\nlet a;\n".into());
        let kids = [ChildRef { id: 43, title: "Child".into(), state_label: "Done".into(), is_completed: true }];
        let text = format_agent_prompt(&t, Some((7, "Epic".into())), &kids);
        let expected = "# Fix login\n\nSteps:\n```js\nlet a;\n```\n\n## Parent\n#7 Epic\n\n## Sub-issues\n- [x] #43 Child (Done)\n\n---\nThis task is LizMeter todo #42. Re-read it with the lizmeter-todo MCP server:\n`todo_list` with `id: 42`. List its sub-issues with `todo_list` and `parentId: 42`.\nMark it done with `todo_complete`, or update it with `todo_update`.";
        assert_eq!(text, expected);
    }

    #[test]
    fn page_width_clamps_between_40_and_96_rem() {
        assert!((page_max_width(1200.0) - 936.0).abs() < 0.01);
        assert_eq!(page_max_width(600.0), 640.0);
        assert_eq!(page_max_width(3000.0), 1536.0);
    }
}

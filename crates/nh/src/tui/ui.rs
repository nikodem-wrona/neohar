//! What `nh tui` draws: the nodes and the tasks, one task, and the boxes for a new task, an
//! answer, a retry and a cancel.

use nh_a2a::app::TaskDetail;
use nh_a2a::types::TaskState;
use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Clear, List, ListItem, ListState, Paragraph, Row, Table, TableState, Wrap,
};
use serde_json::Value;

use super::app::{App, Field, Focus, HARNESSES, Modal, PROFILES, STATES};
use crate::cli::time;

pub fn state_color(state: TaskState) -> Color {
    match state {
        TaskState::Submitted => Color::Blue,
        TaskState::Working => Color::Yellow,
        TaskState::InputRequired => Color::Magenta,
        TaskState::Completed => Color::Green,
        TaskState::Failed | TaskState::Rejected => Color::Red,
        _ => Color::DarkGray,
    }
}

pub fn draw(frame: &mut Frame, app: &App) {
    let [top, body, bottom] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    draw_top(frame, app, top);
    match (&app.card, &app.detail) {
        (Some(card), _) => draw_card(frame, app, card, body),
        (None, Some(detail)) => draw_detail(frame, app, detail, body),
        (None, None) => draw_lists(frame, app, body),
    }
    let keys = match (&app.modal, &app.card, &app.detail) {
        (Some(_), _, _) => "Enter: send  Esc: close",
        (None, Some(_), _) => "↑↓: scroll  g: reload  Esc: back  ?: help",
        (None, None, Some(_)) => "a: answer  c: cancel  r: retry  ↑↓: scroll  Esc: back  ?: help",
        (None, None, None) => {
            "n: new task  Enter: open  Tab: nodes/tasks  s: state  q: quit  ?: help"
        }
    };
    let line = Line::from(vec![
        Span::raw(app.status.clone()),
        Span::raw("  "),
        Span::styled(keys, Style::new().fg(Color::DarkGray)),
    ]);
    frame.render_widget(Paragraph::new(line), bottom);
    if let Some(modal) = &app.modal {
        draw_modal(frame, app, modal);
    }
}

fn draw_top(frame: &mut Frame, app: &App, area: Rect) {
    let (text, color) = if app.connected {
        ("connected", Color::Green)
    } else {
        ("not connected", Color::Red)
    };
    let mut spans = vec![
        Span::styled("neohar", Style::new().bold()),
        Span::raw("  "),
        Span::raw(app.server.clone()),
        Span::raw("  "),
        Span::styled(text, Style::new().fg(color)),
    ];
    if let Some(version) = &app.server_version {
        spans.push(Span::styled(
            format!("  server {version}"),
            Style::new().fg(Color::DarkGray),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn focused(block: Block<'_>, on: bool) -> Block<'_> {
    if on {
        block.border_style(Style::new().fg(Color::Cyan))
    } else {
        block
    }
}

fn draw_lists(frame: &mut Frame, app: &App, area: Rect) {
    let [left, right] =
        Layout::horizontal([Constraint::Length(26), Constraint::Min(20)]).areas(area);

    let mut items = vec![ListItem::new("All nodes")];
    for node in &app.nodes {
        let (dot, color) = if node.online {
            ("●", Color::Green)
        } else {
            ("○", Color::DarkGray)
        };
        let mut spans = vec![
            Span::styled(dot, Style::new().fg(color)),
            Span::raw(format!(" {}", node.node)),
        ];
        if node.busy > 0 {
            spans.push(Span::styled(
                format!("  busy {}", node.busy),
                Style::new().fg(Color::Yellow),
            ));
        }
        if node.queued > 0 {
            spans.push(Span::styled(
                format!("  queued {}", node.queued),
                Style::new().fg(Color::Magenta),
            ));
        }
        items.push(ListItem::new(Line::from(spans)));
    }
    let nodes = List::new(items)
        .block(focused(
            Block::bordered().title(" Nodes "),
            app.focus == Focus::Nodes,
        ))
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
    let mut state = ListState::default().with_selected(Some(app.node_cursor));
    frame.render_stateful_widget(nodes, left, &mut state);

    let filter = STATES
        .get(app.state_filter)
        .copied()
        .flatten()
        .map_or("all", TaskState::short);
    let visible = app.visible();
    let rows = visible.iter().map(|row| {
        let state = if row.queued {
            "QUEUED".to_owned()
        } else {
            row.state.short().to_owned()
        };
        Row::new(vec![
            Span::styled(state, Style::new().fg(state_color(row.state))),
            Span::raw(row.node.clone()),
            Span::raw(row.title.clone()),
            Span::raw(time(&row.updated_at)),
        ])
    });
    let title = format!(" Tasks ({filter}, {}) ", visible.len());
    let table = Table::new(
        rows,
        [
            Constraint::Length(15),
            Constraint::Length(10),
            Constraint::Min(10),
            Constraint::Length(8),
        ],
    )
    .header(Row::new(["State", "Node", "Title", "Updated"]).style(Style::new().bold()))
    .block(focused(
        Block::bordered().title(title),
        app.focus == Focus::Tasks,
    ))
    .row_highlight_style(Style::new().add_modifier(Modifier::REVERSED));
    let mut state = TableState::default().with_selected(
        (app.focus == Focus::Tasks && !visible.is_empty()).then_some(app.task_cursor),
    );
    frame.render_stateful_widget(table, right, &mut state);
}

/// The lines of one task: what it is, its history, the question, the result.
pub fn detail_lines(detail: &TaskDetail) -> Vec<Line<'static>> {
    let row = &detail.row;
    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                row.state.short().to_owned(),
                Style::new().fg(state_color(row.state)).bold(),
            ),
            Span::raw(format!("  {}/{}", row.node, row.task_id)),
        ]),
        Line::from(format!(
            "project {}  harness {}  started {}",
            row.project.as_deref().unwrap_or("-"),
            row.harness,
            time(&row.created_at)
        )),
    ];
    if let Some(parent) = &detail.parent {
        lines.push(Line::raw(format!("delegated by {parent}")));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled("Prompt", Style::new().bold()));
    for text in detail.prompt.lines() {
        lines.push(Line::raw(format!("  {text}")));
    }
    if !detail.children.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::styled("Delegated tasks", Style::new().bold()));
        for child in &detail.children {
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    format!("{:<15}", child.state.short()),
                    Style::new().fg(state_color(child.state)),
                ),
                Span::raw(format!("{}/{}  {}", child.node, child.task_id, child.title)),
            ]));
        }
    }
    if !detail.task.history.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::styled("History", Style::new().bold()));
    }
    for message in &detail.task.history {
        let reason = message
            .meta_str(nh_a2a::ext::key::REASON)
            .map(|reason| format!(" [{reason}]"))
            .unwrap_or_default();
        lines.push(Line::raw(format!(
            "  {}{reason}",
            message.text_content().trim()
        )));
    }
    if let Some(question) = &detail.question {
        lines.push(Line::raw(""));
        let heading = match &question.permission {
            Some(_) => "Permission (y: allow  A: always allow  n: deny  a: answer)",
            None => "Question (a: answer)",
        };
        lines.push(Line::styled(
            heading,
            Style::new().fg(Color::Magenta).bold(),
        ));
        for text in question.text.lines() {
            lines.push(Line::raw(format!("  {text}")));
        }
        if let Some(permission) = &question.permission
            && !permission.detail.is_empty()
        {
            lines.push(Line::styled(
                format!("  {}: {}", permission.tool, permission.detail),
                Style::new().fg(Color::Yellow).bold(),
            ));
        }
        for (number, option) in question.options.iter().flatten().enumerate() {
            lines.push(Line::raw(format!("    {}. {option}", number + 1)));
        }
    }
    let result = detail
        .task
        .artifacts
        .iter()
        .find(|artifact| artifact.name.as_deref() == Some("result"));
    for part in result
        .map(|artifact| artifact.parts.as_slice())
        .unwrap_or_default()
    {
        if let Some(text) = &part.text {
            lines.push(Line::raw(""));
            lines.push(Line::styled("Result", Style::new().bold()));
            for text in text.trim().lines() {
                lines.push(Line::raw(format!("  {text}")));
            }
        }
        let files = part
            .data
            .as_ref()
            .and_then(|data| data.get("changedFiles"))
            .and_then(Value::as_array);
        if let Some(files) = files {
            lines.push(Line::raw(""));
            lines.push(Line::styled("Changed files", Style::new().bold()));
            if files.is_empty() {
                lines.push(Line::raw("  none"));
            }
            for file in files {
                lines.push(Line::raw(format!(
                    "  {:<9} {}",
                    file.get("change").and_then(Value::as_str).unwrap_or("?"),
                    file.get("path").and_then(Value::as_str).unwrap_or("?")
                )));
            }
        }
    }
    lines
}

fn draw_card(frame: &mut Frame, app: &App, card: &nh_a2a::types::AgentCard, area: Rect) {
    let lines: Vec<Line> = crate::cli::card_lines(card)
        .into_iter()
        .map(Line::raw)
        .collect();
    let paragraph = Paragraph::new(lines)
        .block(Block::bordered().title(format!(" Node {} ", card.name)))
        .wrap(Wrap { trim: false })
        .scroll((app.scroll, 0));
    frame.render_widget(paragraph, area);
}

fn draw_detail(frame: &mut Frame, app: &App, detail: &TaskDetail, area: Rect) {
    let paragraph = Paragraph::new(detail_lines(detail))
        .block(Block::bordered().title(format!(" {} ", detail.row.title)))
        .wrap(Wrap { trim: false })
        .scroll((app.scroll, 0));
    frame.render_widget(paragraph, area);
}

fn popup(frame: &mut Frame, title: &str, width: u16, height: u16) -> Rect {
    let [area] = Layout::horizontal([Constraint::Length(width)])
        .flex(Flex::Center)
        .areas(frame.area());
    let [area] = Layout::vertical([Constraint::Length(height)])
        .flex(Flex::Center)
        .areas(area);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Block::bordered()
            .title(format!(" {title} "))
            .border_style(Style::new().fg(Color::Cyan)),
        area,
    );
    area.inner(ratatui::layout::Margin::new(1, 1))
}

fn field<'a>(label: &'a str, value: String, active: bool) -> Line<'a> {
    let style = if active {
        Style::new().fg(Color::Cyan).bold()
    } else {
        Style::new()
    };
    let cursor = if active { "▏" } else { "" };
    Line::from(vec![
        Span::styled(format!("{label:<9}"), style),
        Span::raw(value),
        Span::styled(cursor, Style::new().fg(Color::Cyan)),
    ])
}

fn draw_modal(frame: &mut Frame, app: &App, modal: &Modal) {
    match modal {
        Modal::Help => {
            let inner = popup(frame, "Keys", 60, 18);
            let text = [
                "Lists:   ↑↓ or j k move, Tab nodes/tasks, Enter open",
                "         Enter on a node opens its card",
                "         s steps through the states, n new task",
                "         g reloads, q quits",
                "A task:  a answers the question (a number picks an option)",
                "         y allows, A always allows, n denies a permission",
                "         c cancels, r retries a FAILED task",
                "         ↑↓ PgUp PgDn scroll, Esc back",
                "New:     Tab moves, ←→ change node, profile, harness",
                "         Enter sends",
                "",
                "A bell rings when a task asks or ends.",
                "Ctrl-C quits everywhere. Any key closes this box.",
            ];
            frame.render_widget(Paragraph::new(text.map(Line::raw).to_vec()), inner);
        }
        Modal::Cancel => {
            let inner = popup(frame, "Cancel", 44, 3);
            frame.render_widget(
                Paragraph::new("Cancel this task? y: yes, any other key: no"),
                inner,
            );
        }
        Modal::Answer(text) => {
            let inner = popup(frame, "Answer", 70, 6);
            let question = app
                .detail
                .as_ref()
                .and_then(|detail| detail.question.as_ref())
                .map(|question| question.text.clone())
                .unwrap_or_default();
            frame.render_widget(
                Paragraph::new(vec![
                    Line::raw(question),
                    Line::raw(""),
                    field("Answer", text.clone(), true),
                ])
                .wrap(Wrap { trim: false }),
                inner,
            );
        }
        Modal::Retry(text) => {
            let inner = popup(frame, "Retry", 70, 5);
            frame.render_widget(
                Paragraph::new(vec![
                    Line::raw("Run the task again. Leave the text empty to send \"continue\"."),
                    Line::raw(""),
                    field("Text", text.clone(), true),
                ]),
                inner,
            );
        }
        Modal::New(form) => {
            let inner = popup(frame, "New task", 72, 10);
            let node = app
                .nodes
                .get(form.node)
                .map(|row| {
                    let online = if row.online { "online" } else { "offline" };
                    format!("◀ {} ▶  ({online})", row.node)
                })
                .unwrap_or_default();
            let profile = format!(
                "◀ {} ▶",
                PROFILES[form.profile].unwrap_or("default of the node")
            );
            let mut project = field(
                "Project",
                form.project.clone(),
                form.field == Field::Project,
            );
            if form.project.is_empty() {
                project.spans.push(Span::styled(
                    "default of the node",
                    Style::new().fg(Color::DarkGray),
                ));
            }
            let lines = vec![
                field("Node", node, form.field == Field::Node),
                project,
                field("Profile", profile, form.field == Field::Profile),
                field(
                    "Harness",
                    format!("◀ {} ▶", HARNESSES[form.harness]),
                    form.field == Field::Harness,
                ),
                Line::raw(""),
                field("Prompt", form.prompt.clone(), form.field == Field::Prompt),
            ];
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
        }
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::tui::app::tests::{detail, node, row};
    use nh_a2a::ext::Question;

    fn screen(app: &App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let mut text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                text.push_str(buffer[(x, y)].symbol());
            }
            text.push('\n');
        }
        text
    }

    #[test]
    fn opens_and_draws_the_page_of_a_node() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let mut app = App::new("ws://pi:7700/app".into());
        app.set_nodes(vec![node("mac-1", true), node("win", true)]);
        app.on_key(key(KeyCode::Tab));
        app.on_key(key(KeyCode::Down));
        app.on_key(key(KeyCode::Down));
        assert_eq!(
            app.on_key(key(KeyCode::Enter)),
            Some(crate::tui::app::Action::OpenNode("win".into()))
        );
        app.card = Some(
            serde_json::from_value(serde_json::json!({
                "name": "win",
                "description": "Windows PC with an RTX GPU",
                "version": "abc",
                "capabilities": {"extensions": [
                    {"uri": "urn:neohar:ext:device:v1", "params": {"os": "windows", "arch": "x86_64", "cpus": 16, "memoryGb": 31.9, "gpu": "RTX 4080"}},
                    {"uri": "urn:neohar:ext:tools:v1", "params": {"tools": [{"name": "git", "version": "2.47.0"}, {"name": "unity"}]}}
                ]},
                "skills": [{"id": "unity-build", "name": "Unity builds", "description": "", "tags": ["unity"]}]
            }))
            .unwrap(),
        );
        let text = screen(&app);
        for needle in [
            "Node win",
            "Windows PC with an RTX GPU",
            "windows x86_64, 16 CPUs, 31.9 GB, GPU RTX 4080",
            "git 2.47.0, unity",
            "unity-build: Unity builds [unity]",
        ] {
            assert!(text.contains(needle), "no {needle:?} in:\n{text}");
        }
        assert_eq!(app.on_key(key(KeyCode::Esc)), None);
        assert!(app.card.is_none());
    }

    #[test]
    fn draws_the_parent_and_the_children_of_a_task() {
        let mut app = App::new("ws://pi:7700/app".into());
        let mut parent = detail(row("mac-1", "p", TaskState::InputRequired), None);
        parent.parent = Some("mac-2/g".into());
        parent.children = vec![row("pi", "c", TaskState::Working)];
        app.detail = Some(parent);
        let text = screen(&app);
        for needle in [
            "delegated by mac-2/g",
            "Delegated tasks",
            "WORKING",
            "pi/c  Task c",
        ] {
            assert!(text.contains(needle), "no {needle:?} in:\n{text}");
        }
    }

    #[test]
    fn draws_the_lists() {
        let mut app = App::new("ws://pi:7700/app".into());
        app.connected = true;
        app.set_nodes(vec![node("mac-1", true), node("pi", false)]);
        app.set_tasks(vec![row("mac-1", "a", TaskState::InputRequired)]);
        let text = screen(&app);
        for needle in [
            "connected",
            "● mac-1",
            "○ pi",
            "INPUT_REQUIRED",
            "Task a",
            "Tasks (all, 1)",
        ] {
            assert!(text.contains(needle), "no {needle:?} in:\n{text}");
        }
    }

    #[test]
    fn draws_a_task_with_its_question() {
        let mut app = App::new(String::new());
        app.detail = Some(detail(
            row("mac-1", "a", TaskState::InputRequired),
            Some(Question {
                question_id: "q1".into(),
                text: "Which color?".into(),
                options: Some(vec!["red".into(), "blue".into()]),
                asked_at: String::new(),
                permission: None,
            }),
        ));
        app.modal = Some(Modal::Answer("2".into()));
        let text = screen(&app);
        for needle in ["Paint the button", "Which color?", "2. blue", "Answer   2"] {
            assert!(text.contains(needle), "no {needle:?} in:\n{text}");
        }
    }

    #[test]
    fn draws_a_permission_request() {
        let mut app = App::new(String::new());
        app.detail = Some(detail(
            row("mac-1", "a", TaskState::InputRequired),
            Some(Question {
                question_id: "q1".into(),
                text: "The agent asks to use the command `open -a Steam`.".into(),
                options: Some(vec!["Allow".into(), "Always allow".into(), "Deny".into()]),
                asked_at: String::new(),
                permission: Some(nh_a2a::ext::Permission {
                    tool: "Bash".into(),
                    detail: "open -a Steam".into(),
                }),
            }),
        ));
        let text = screen(&app);
        for needle in [
            "Permission (y: allow",
            "Bash: open -a Steam",
            "1. Allow",
            "2. Always allow",
        ] {
            assert!(text.contains(needle), "no {needle:?} in:\n{text}");
        }
    }
}

use std::{io, time::Duration};

use backend::database::LibraryItem;
use crossterm::{
    event::{self, Event, KeyCode},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Paragraph, Row, Table},
};

pub fn run() -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let result = app(&mut terminal);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    result
}

fn app(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> io::Result<()> {
    let backend = backend::init();
    let mut selected = 0usize;
    loop {
        let items = backend.database.get_library().unwrap_or_default();
        if !items.is_empty() {
            selected = selected.min(items.len() - 1);
        }
        terminal.draw(|frame| draw(frame, &items, selected))?;

        if event::poll(Duration::from_millis(200))? {
            if let Event::Key(key) = event::read()? {
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                    KeyCode::Down | KeyCode::Char('j') if selected + 1 < items.len() => {
                        selected += 1
                    }
                    KeyCode::Up | KeyCode::Char('k') if selected > 0 => selected -= 1,
                    _ => {}
                }
            }
        }
    }
}

fn draw(frame: &mut ratatui::Frame<'_>, items: &[LibraryItem], selected: usize) {
    let chunks = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(5),
        Constraint::Length(1),
    ])
    .split(frame.area());
    let title = Paragraph::new(Line::from(vec![
        Span::styled(
            " NITROTRACK ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("/ Linux Library"),
    ]))
    .block(Block::default().borders(Borders::BOTTOM));
    frame.render_widget(title, chunks[0]);

    let rows = items.iter().enumerate().map(|(index, item)| {
        let progress = match (item.total_progress, item.progress_unit.as_deref()) {
            (Some(total), Some(unit)) => format!("{}/{} {}", item.progress, total, unit),
            (_, Some(unit)) => format!("{} {}", item.progress, unit),
            _ => format!("{}", item.progress),
        };
        let score = item
            .score
            .map(|score| format!("{score:.1}"))
            .unwrap_or_else(|| "—".into());
        let style = if index == selected {
            Style::default().fg(Color::Black).bg(Color::Cyan)
        } else {
            Style::default()
        };
        Row::new(vec![
            Cell::from(item.title.clone()),
            Cell::from(item.media_type.clone()),
            Cell::from(item.status.replace('_', " ")),
            Cell::from(progress),
            Cell::from(score),
        ])
        .style(style)
    });
    let table = Table::new(
        rows,
        [
            Constraint::Percentage(40),
            Constraint::Length(10),
            Constraint::Percentage(20),
            Constraint::Percentage(20),
            Constraint::Length(8),
        ],
    )
    .header(
        Row::new(["Title", "Type", "Status", "Progress", "Score"])
            .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(Block::default().title(" Library ").borders(Borders::ALL))
    .row_highlight_style(Style::default().fg(Color::Black).bg(Color::Cyan));
    frame.render_widget(table, chunks[1]);

    let footer = Paragraph::new("↑/↓ or j/k: navigate   q/Esc: quit")
        .style(Style::default().fg(Color::DarkGray));
    frame.render_widget(
        footer,
        Rect {
            x: chunks[2].x,
            y: chunks[2].y,
            width: chunks[2].width,
            height: 1,
        },
    );
}

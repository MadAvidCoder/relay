use std::collections::HashMap;

use super::Popup;
use crate::{App, popup::InfoPopup};
use anyhow::Result;
use async_trait::async_trait;
use crossterm::event::{Event, KeyCode};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState},
};
use ratatui_textarea::TextArea;
use relay_common::{ClientProtocol, User};
use strum::Display;
use uuid::Uuid;

// TODO: Implement searching
#[derive(Debug, PartialEq)]
pub enum CommandMode {
    SearchContacts,
    SearchConvs,
    SearchMsgs,
    Command,
}

impl CommandMode {
    pub fn to_operator(&self) -> Option<char> {
        match self {
            Self::SearchContacts => Some('%'),
            Self::SearchConvs => Some('#'),
            Self::SearchMsgs => Some('/'),
            _ => None,
        }
    }
    pub fn from_operator(op: char) -> Option<Self> {
        match op {
            '#' => Some(Self::SearchConvs),
            '/' => Some(Self::SearchMsgs),
            '%' => Some(Self::SearchContacts),
            _ => None,
        }
    }
    pub fn to_colour(&self) -> Color {
        match self {
            Self::SearchContacts => Color::LightRed,
            Self::SearchConvs => Color::LightBlue,
            Self::SearchMsgs => Color::LightMagenta,
            Self::Command => Color::LightGreen,
        }
    }
    pub fn to_string(&self) -> &str {
        match self {
            Self::SearchContacts => "Search Contacts",
            Self::SearchConvs => "Search for a Conversation",
            Self::SearchMsgs => "Search all Messages",
            Self::Command => "Execute a Command",
        }
    }
}

#[derive(Debug)]
pub struct PalettePopup {
    pub text: Box<TextArea<'static>>,
    pub selection: Option<Command>,
    pub results: Vec<Command>,
    pub scroll: ScrollbarState,
    pub mode: CommandMode,
}

#[async_trait(?Send)]
impl Popup for PalettePopup {
    fn draw(&mut self, frame: &mut Frame, _contacts: &[User]) {
        let area = frame
            .area()
            .centered(super::POPUP_SIZE.0, super::POPUP_SIZE.1);
        frame.render_widget(Clear, area);
        let block = Block::default()
            .title(format!(" {} ", self.mode.to_string()))
            .title_style(Style::new().fg(self.mode.to_colour()))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Yellow))
            .style(Style::default().bg(Color::Black));
        frame.render_widget(&block, area);

        let inner = block.inner(area);
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(2),
                Constraint::Fill(1),
                Constraint::Length(2),
            ])
            .split(inner);

        let res_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Fill(1),
            ])
            .split(chunks[1]);

        self.scroll = self
            .scroll
            .content_length(
                self.results
                    .len()
                    .saturating_sub(res_chunks[2].height as usize)
                    .max(1),
            )
            .viewport_content_length(res_chunks[2].height as usize);
        if let Some(sel) = &self.selection
            && let Some(pos) = self.results.iter().position(|a| a == sel)
        {
            if pos < self.scroll.get_position() {
                self.scroll = self.scroll.position(pos);
            } else if pos >= self.scroll.get_position() + (res_chunks[2].height as usize) {
                self.scroll = self
                    .scroll
                    .position(pos - (res_chunks[2].height as usize) + 1);
            }
        };
        self.scroll = self.scroll.position(
            self.scroll.get_position().min(
                self.results
                    .len()
                    .saturating_sub((res_chunks[2].height) as usize),
            ),
        );

        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalLeft)
                .begin_symbol(None)
                .end_symbol(None),
            res_chunks[0],
            &mut self.scroll,
        );

        let area = if let Some(op) = self.mode.to_operator() {
            let text_area = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(2), Constraint::Fill(1)])
                .split(chunks[0]);
            frame.render_widget(
                Paragraph::new(format!("{op} "))
                    .fg(self.mode.to_colour())
                    .block(
                        Block::default()
                            .borders(Borders::BOTTOM)
                            .fg(self.mode.to_colour()),
                    ),
                text_area[0],
            );
            text_area[1]
        } else {
            chunks[0]
        };
        self.text.set_block(
            self.text
                .block()
                .cloned()
                .unwrap_or(Block::default().borders(Borders::BOTTOM))
                .border_style(Style::default().fg(self.mode.to_colour())),
        );
        frame.render_widget(&*self.text, area);

        frame.render_widget(
            Paragraph::new(
                self.results
                    .iter()
                    .map(|comm| {
                        Line::from(comm.to_string()).style(Style::default().bold().fg(
                            if let Some(sel) = &self.selection
                                && comm == sel
                            {
                                Color::Cyan
                            } else {
                                Color::Reset
                            },
                        ))
                    })
                    .collect::<Vec<Line>>(),
            )
            .scroll((self.scroll.get_position() as u16, 0)),
            res_chunks[2],
        );
        frame.render_widget(
            Paragraph::new("%: Search | Enter: select | ↑/↓: navigate | Esc: close")
                .style(Style::default().italic().gray().dim())
                .block(Block::default().borders(Borders::TOP))
                .centered(),
            chunks[2],
        );
    }

    async fn handle_event(&mut self, event: Event, app: &mut App) -> Result<bool> {
        if let Event::Key(k) = event
            && k.is_press()
        {
            match k.code {
                KeyCode::Up => {
                    if let Some(sel) = self.selection {
                        self.selection = self
                            .results
                            .get(
                                self.results
                                    .iter()
                                    .position(|a| *a == sel)
                                    .unwrap_or(0)
                                    .saturating_sub(1),
                            )
                            .copied();
                    } else {
                        self.selection = self.results.first().copied();
                    }
                }
                KeyCode::Down => {
                    if let Some(sel) = self.selection {
                        self.selection = self
                            .results
                            .get(
                                self.results
                                    .iter()
                                    .position(|a| *a == sel)
                                    .unwrap_or(0)
                                    .saturating_add(1)
                                    .min(self.results.len().saturating_sub(1)),
                            )
                            .copied();
                    } else {
                        self.selection = self.results.first().copied();
                    }
                }
                KeyCode::Enter => {
                    if let Some(sel) = self.selection {
                        return Ok(sel.execute(self, app).await.unwrap_or_else(|err| {
                            app.popup = Some(Box::new(InfoPopup {
                                title: "Error".to_string(),
                                message: err.to_string(),
                                colour: Color::Red,
                            }));
                            true
                        }));
                    }
                }
                KeyCode::Tab => {} // nothing
                KeyCode::Char(c)
                    if let Some(command) = CommandMode::from_operator(c)
                        && self.text.lines()[0].trim().is_empty() =>
                {
                    self.mode = command;
                }
                KeyCode::Backspace
                    if self.text.lines()[0].trim().is_empty()
                        && self.mode != CommandMode::Command =>
                {
                    self.mode = CommandMode::Command;
                }
                _ => {
                    self.text.input(event);
                    self.results = Command::ranked(&self.text.lines()[0], 0.65);
                    if !self
                        .selection
                        .is_some_and(|sel| self.results.contains(&sel))
                    {
                        self.selection = self.results.first().copied();
                    }
                }
            };
        }
        Ok(false)
    }
}

#[derive(Debug, Clone, Copy, Display, PartialEq, Eq)]
pub enum Command {
    #[strum(to_string = "New DM")]
    NewDM,
    #[strum(to_string = "New Group")]
    NewGroup,
    #[strum(to_string = "Add Contact")]
    NewContact,
    #[strum(to_string = "Search Contacts (%)")]
    SearchContacts,
    #[strum(to_string = "Search Conversations (#)")]
    SearchConvs,
    #[strum(to_string = "Search all Messages (/)")]
    SearchMsgs,
}

impl Command {
    pub fn all() -> Vec<Self> {
        vec![
            Self::SearchContacts,
            Self::SearchConvs,
            Self::SearchMsgs,
            Self::NewDM,
            Self::NewGroup,
            Self::NewContact,
        ]
    }

    pub async fn execute(&self, palette: &mut PalettePopup, app: &mut App) -> Result<bool> {
        match self {
            Command::NewDM => {
                let mut search = Box::new(TextArea::default());
                search.set_cursor_line_style(Style::default());
                search.set_block(
                    Block::default()
                        .borders(Borders::BOTTOM)
                        .title_bottom(Line::from(vec![
                            "── Search Users ".into(),
                            "(Enter to add) ".italic().dim(),
                        ]))
                        .title_bottom(
                            Line::from(vec![Span::from(" 0 selected "), Span::from("─")])
                                .right_aligned(),
                        ),
                );

                search.set_cursor_style(Style::default().slow_blink().reversed());

                let me = if let Some(user) = &app.user {
                    user.id
                } else {
                    Uuid::nil()
                };

                let all: Vec<Uuid> = app
                    .contacts
                    .iter()
                    .filter_map(|a| if a.id == me { None } else { Some(a.id) })
                    .collect();
                app.popup = Some(Box::new(super::new_dm::NewDMPopup {
                    search,
                    selection: all.first().copied(),
                    results: all,
                    scroll: ScrollbarState::new(0),
                }));
                Ok(true)
            }
            Command::NewGroup => {
                let mut name = Box::new(TextArea::default());
                name.set_cursor_line_style(Style::default());
                name.set_block(
                    Block::default()
                        .borders(Borders::BOTTOM)
                        .title_bottom(Line::from(vec![
                            "⎯⎯ Group Name".into(),
                            " (optional) ".italic().dim(),
                        ]))
                        .border_style(Style::new().yellow()),
                );
                name.set_cursor_style(Style::default().slow_blink().reversed());
                let mut search = Box::new(TextArea::default());
                search.set_cursor_line_style(Style::default());
                search.set_block(
                    Block::default()
                        .borders(Borders::BOTTOM)
                        .title_bottom(Line::from(vec![
                            "── Search Users ".into(),
                            "(Enter to add) ".italic().dim(),
                        ]))
                        .title_bottom(
                            Line::from(vec![Span::from(" 0 selected "), Span::from("─")])
                                .right_aligned(),
                        ),
                );
                search.set_cursor_style(Style::default());

                let me = if let Some(u) = &app.user {
                    u.id
                } else {
                    Uuid::nil()
                };

                let all: Vec<Uuid> = app
                    .contacts
                    .iter()
                    .filter_map(|a| if a.id == me { None } else { Some(a.id) })
                    .collect();
                app.popup = Some(Box::new(super::new_group::NewGroupPopup {
                    name,
                    selection: all.first().copied(),
                    search,
                    results: all,
                    added: Vec::new(),
                    focus: super::new_group::NewGroupFocus::Name,
                    scroll: ScrollbarState::new(0).viewport_content_length(10),
                }));
                Ok(true)
            }
            Command::NewContact => {
                let mut name = Box::new(TextArea::default());
                name.set_cursor_line_style(Style::default());
                name.set_block(
                    Block::default()
                        .borders(Borders::BOTTOM)
                        .title_bottom(Line::from("⎯⎯ Contact Name "))
                        .border_style(Style::new().yellow()),
                );
                name.set_cursor_style(Style::default().slow_blink().reversed());
                let mut search = Box::new(TextArea::default());
                search.set_cursor_line_style(Style::default());
                search.set_block(Block::default().borders(Borders::BOTTOM).title_bottom(
                    Line::from(vec![
                        "── Search Users ".into(),
                        "(Enter to add) ".italic().dim(),
                    ]),
                ));
                search.set_cursor_style(Style::default());
                app.tx.send(ClientProtocol::GetUsers).await?;
                app.popup = Some(Box::new(super::new_contact::NewContactPopup {
                    name,
                    selection: None,
                    search,
                    all: HashMap::new(),
                    results: Vec::new(),
                    focus: super::new_contact::NewContactFocus::Name,
                    scroll: ScrollbarState::new(0).viewport_content_length(10),
                }));
                Ok(true)
            }
            Command::SearchContacts => {
                palette.mode = CommandMode::SearchContacts;
                palette.text.clear();
                Ok(false)
            }
            Command::SearchConvs => {
                palette.mode = CommandMode::SearchConvs;
                palette.text.clear();
                Ok(false)
            }
            Command::SearchMsgs => {
                palette.mode = CommandMode::SearchMsgs;
                palette.text.clear();
                Ok(false)
            }
        }
    }

    pub fn ranked(query: &str, thresh: f64) -> Vec<Self> {
        let query = query.to_lowercase();
        if query.trim().is_empty() {
            return Self::all();
        }
        let mut all: Vec<_> = Self::all()
            .into_iter()
            .map(|f| {
                let score = f.matches(query.trim());
                (f, score)
            })
            .filter(|(_, score)| *score >= thresh)
            .collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        all.into_iter().map(|(com, _)| com).collect()
    }

    pub fn matches(&self, query: &str) -> f64 {
        let score = strsim::jaro_winkler(&self.to_string().to_lowercase(), query);
        if score.is_finite() { score } else { 0.0f64 }
    }
}

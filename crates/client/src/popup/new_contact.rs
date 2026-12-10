use std::collections::HashMap;

use anyhow::{Result, anyhow};
use async_trait::async_trait;
use crossterm::event::{Event, KeyCode};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
    style::{Color, Style, Stylize},
    text::Line,
    widgets::{Block, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState},
};
use ratatui_textarea::TextArea;
use relay_common::{Conversation, User};
use uuid::Uuid;

use crate::{App, local_db, popup::Popup};

#[derive(Debug, PartialEq)]
pub enum NewContactFocus {
    Name,
    Search,
}

#[derive(Debug)]
pub struct NewContactPopup {
    pub all: HashMap<Uuid, String>,
    pub name: Box<TextArea<'static>>,
    pub search: Box<TextArea<'static>>,
    pub results: Vec<Uuid>,
    pub focus: NewContactFocus,
    pub selection: Option<Uuid>,
    pub scroll: ScrollbarState,
}

#[async_trait(?Send)]

impl Popup for NewContactPopup {
    fn draw(
        &mut self,
        frame: &mut Frame,
        _contacts: &[User],
        _conversations: &[(Conversation, usize)],
    ) {
        let area = frame
            .area()
            .centered(super::POPUP_SIZE.0, super::POPUP_SIZE.1);
        frame.render_widget(Clear, area);

        let block = Block::default()
            .title(" Create Contact ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Yellow))
            .style(Style::default().bg(Color::Black));
        frame.render_widget(&block, area);

        let inner = block.inner(area);
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(2),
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
            .split(chunks[2]);
        if self
            .selection
            .is_none_or(|sel| !self.results.contains(&sel))
        {
            self.selection = self.results.first().copied();
        }

        self.scroll = self
            .scroll
            .content_length(
                self.results
                    .len()
                    .saturating_sub(res_chunks[2].height as usize)
                    .max(1),
            )
            .viewport_content_length(res_chunks[2].height as usize);
        if let Some(sel) = self.selection
            && let Some(pos) = self.results.iter().position(|a| *a == sel)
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

        self.name.set_block(
            self.name
                .block()
                .cloned()
                .unwrap_or(
                    Block::default()
                        .borders(Borders::BOTTOM)
                        .title_bottom(Line::from("── Contact Name ")),
                )
                .border_style(if self.focus == NewContactFocus::Name {
                    Style::new().cyan()
                } else {
                    Style::new().dark_gray()
                }),
        );
        self.search.set_block(
            Block::default()
                .borders(Borders::BOTTOM)
                .title_bottom(Line::from(vec![
                    "── Search Users ".into(),
                    "(existing contacts hidden) ".italic().dim(),
                ]))
                .border_style(if self.focus == NewContactFocus::Search {
                    Style::new().cyan()
                } else {
                    Style::new().dark_gray()
                }),
        );

        frame.render_widget(&*self.name, chunks[0]);
        frame.render_widget(&*self.search, chunks[1]);

        frame.render_widget(
            Paragraph::new(
                self.results
                    .iter()
                    .filter_map(|uid| {
                        let user = self.all.get(uid)?;
                        Some(Line::from(format!("@{} ", user.clone())).style(
                            if let Some(sel) = self.selection
                                && *uid == sel
                                && self.focus == NewContactFocus::Search
                            {
                                Style::new().bold().fg(Color::Cyan)
                            } else {
                                Style::new()
                            },
                        ))
                    })
                    .collect::<Vec<Line>>(),
            )
            .scroll((self.scroll.get_position() as u16, 0)),
            res_chunks[2],
        );
        frame.render_widget(
            Paragraph::new("Tab: switch field | Enter: confirm |  Esc: cancel")
                .style(Style::default().italic().gray().dim())
                .block(Block::default().borders(Borders::TOP))
                .centered(),
            chunks[3],
        );
    }

    fn add_loaded_users(
        &mut self,
        users: HashMap<Uuid, String>,
        contacts: &HashMap<Uuid, (User, relay_common::ConnectionStatus)>,
        logged_in: Uuid,
    ) {
        self.all = users;
        self.all.retain(|k, _| {
            !contacts
                .iter()
                .any(|f| f.0 == k && !f.1.0.display_name.trim().is_empty())
                && *k != logged_in
        });
        self.results = self.search(&self.search.lines().join(""), 0.65);
    }

    async fn handle_event(&mut self, event: Event, app: &mut App) -> Result<bool> {
        if let Event::Key(k) = event
            && k.is_press()
        {
            match k.code {
                KeyCode::Up => {
                    if self.focus == NewContactFocus::Search {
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
                }
                KeyCode::Down => {
                    if self.focus == NewContactFocus::Search {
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
                }
                KeyCode::Enter => {
                    if let Some(sel) = self.selection
                        && let display_name = self.name.lines().join("").trim().to_string()
                        && !display_name.is_empty()
                    {
                        let user = User {
                            id: sel,
                            username: self
                                .all
                                .get(&sel)
                                .cloned()
                                .ok_or(anyhow!("User does not exist"))?,
                            display_name,
                        };
                        local_db::save_contact(user.clone(), app.get_db()?).await?;
                        let entry = app
                            .contacts
                            .insert(user.id, (user, relay_common::ConnectionStatus::Offline)); //TODO online vs offline better
                        app.popup = None;
                        return Ok(true);
                    }
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    self.focus = match self.focus {
                        NewContactFocus::Name => {
                            self.search
                                .set_cursor_style(Style::default().slow_blink().reversed());
                            self.name.set_cursor_style(Style::default());
                            NewContactFocus::Search
                        }
                        NewContactFocus::Search => {
                            self.search.set_cursor_style(Style::default());
                            self.name
                                .set_cursor_style(Style::default().slow_blink().reversed());
                            NewContactFocus::Name
                        }
                    }
                }
                _ => match self.focus {
                    NewContactFocus::Name => {
                        self.name.input(event);
                    }
                    NewContactFocus::Search => {
                        self.search.input(event);
                        self.results = self.search(&self.search.lines().join(""), 0.65);
                    }
                },
            };
        }
        Ok(false)
    }
}

impl NewContactPopup {
    fn search(&self, query: &str, thresh: f64) -> Vec<Uuid> {
        let query = query.to_lowercase();
        let query = query.trim();

        if query.is_empty() {
            return self.all.iter().map(|u| *u.0).collect();
        }

        let mut scored: Vec<_> = self
            .all
            .iter()
            .map(|u| {
                (
                    u,
                    strsim::jaro_winkler(&u.1.to_string().to_lowercase(), query),
                )
            })
            .filter(|(_, score)| *score >= thresh)
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        scored.into_iter().map(|(com, _)| *com.0).collect()
    }
}

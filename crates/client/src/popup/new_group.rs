use crate::App;

use super::Popup;
use anyhow::Result;
use async_trait::async_trait;
use crossterm::event::{Event, KeyCode, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState},
};
use ratatui_textarea::TextArea;
use relay_common::{ClientProtocol, Conversation, ConversationType, User};
use uuid::Uuid;

#[derive(Debug, PartialEq)]
pub enum NewGroupFocus {
    Name,
    Search,
}

#[derive(Debug)]

pub struct NewGroupPopup {
    pub name: Box<TextArea<'static>>,
    pub search: Box<TextArea<'static>>,
    pub results: Vec<Uuid>,
    pub added: Vec<Uuid>,
    pub focus: NewGroupFocus,
    pub selection: Option<Uuid>,
    pub scroll: ScrollbarState,
}

#[async_trait(?Send)]
impl Popup for NewGroupPopup {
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
                    if self.focus == NewGroupFocus::Search {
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
                    if k.modifiers.contains(KeyModifiers::CONTROL) {
                        if !self.added.is_empty()
                            && let Some(u) = &app.user
                        {
                            if !self.added.contains(&u.id) {
                                self.added.push(u.id);
                            }
                            let name = self.name.lines().join("").trim().to_string();
                            app.tx
                                .send(ClientProtocol::CreateConversation {
                                    users: self.added.clone(),
                                    name: if name.is_empty() { None } else { Some(name) },
                                    mode: ConversationType::Group,
                                })
                                .await?;
                            app.popup = None;
                            return Ok(true);
                        }
                    } else if self.focus == NewGroupFocus::Search
                        && let Some(sel) = self.selection
                    {
                        if let Some(ind) = self.added.iter().position(|x| *x == sel) {
                            self.added.remove(ind);
                        } else {
                            self.added.push(sel);
                        }
                    }
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    self.focus = match self.focus {
                        NewGroupFocus::Name => {
                            self.search
                                .set_cursor_style(Style::default().slow_blink().reversed());
                            self.name.set_cursor_style(Style::default());
                            NewGroupFocus::Search
                        }
                        NewGroupFocus::Search => {
                            self.search.set_cursor_style(Style::default());
                            self.name
                                .set_cursor_style(Style::default().slow_blink().reversed());
                            NewGroupFocus::Name
                        }
                    }
                }
                _ if k
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {} // prevent weird shortcuts from reaching the textarea input
                _ => match self.focus {
                    NewGroupFocus::Name => {
                        self.name.input(event);
                    }
                    NewGroupFocus::Search => {
                        self.search.input(event);
                        let me = if let Some(u) = &app.user {
                            u.id
                        } else {
                            Uuid::nil()
                        };
                        self.results = app.search_contacts(&self.search.lines().join(""), 0.65);
                        self.results.pop_if(|x| *x == me);
                    }
                },
            };
        }
        Ok(false)
    }

    fn draw(
        &mut self,
        frame: &mut Frame,
        contacts: &[User],
        _conversations: &[(Conversation, usize)],
    ) {
        let area = frame
            .area()
            .centered(super::POPUP_SIZE.0, super::POPUP_SIZE.1);
        frame.render_widget(Clear, area);
        let block = Block::default()
            .title(" New Group ")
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
                        .title_bottom(Line::from(vec![
                            "── Group Name".into(),
                            " (optional) ".italic().dim(),
                        ])),
                )
                .border_style(if self.focus == NewGroupFocus::Name {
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
                    "(Enter to add) ".italic().dim(),
                ]))
                .title_bottom(
                    Line::from(vec![
                        Span::from(format!(" {} selected ", self.added.len())),
                        Span::from("─"),
                    ])
                    .right_aligned(),
                )
                .border_style(if self.focus == NewGroupFocus::Search {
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
                        let user = contacts.iter().find(|c| c.id == *uid)?;
                        Some(
                            Line::from(if !user.display_name.trim().is_empty() {
                                vec![
                                    Span::from(user.display_name.clone()),
                                    Span::from(" "),
                                    Span::from(format!("@{} ", user.username.clone()))
                                        .dim()
                                        .italic(),
                                ]
                            } else {
                                vec![Span::from(format!("@{} ", user.username.clone())).italic()]
                            })
                            .style(if self.added.contains(uid) {
                                if let Some(sel) = self.selection
                                    && user.id == sel
                                    && self.focus == NewGroupFocus::Search
                                {
                                    Style::new().fg(Color::Green).bold()
                                } else {
                                    Style::new().fg(Color::Green)
                                }
                            } else if let Some(sel) = self.selection
                                && user.id == sel
                                && self.focus == NewGroupFocus::Search
                            {
                                Style::new().bold().fg(Color::Cyan)
                            } else {
                                Style::new()
                            }),
                        )
                    })
                    .collect::<Vec<Line>>(),
            )
            .scroll((self.scroll.get_position() as u16, 0)),
            res_chunks[2],
        );
        frame.render_widget(
            Paragraph::new("Tab: switch field | Ctrl+Enter: confirm |  Esc: cancel")
                .style(Style::default().italic().gray().dim())
                .block(Block::default().borders(Borders::TOP))
                .centered(),
            chunks[3],
        );
    }
}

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
use relay_common::{ClientProtocol, Conversation, ConversationType, User};
use uuid::Uuid;

use super::Popup;
use crate::App;
use anyhow::Result;

#[derive(Debug)]
pub struct NewDMPopup {
    pub search: Box<TextArea<'static>>,
    pub results: Vec<Uuid>,
    pub selection: Option<Uuid>,
    pub scroll: ScrollbarState,
}

#[async_trait(?Send)]
impl Popup for NewDMPopup {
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
                    if let Some(sel) = self.selection
                        && let Some(user) = &app.user
                    {
                        app.tx
                            .send(ClientProtocol::CreateConversation {
                                users: vec![sel, user.id],
                                name: None,
                                mode: ConversationType::DM,
                            })
                            .await?;
                        app.popup = None;
                        return Ok(true);
                    }
                }
                _ => {
                    self.search.input(event);
                    let me = if let Some(u) = &app.user {
                        u.id
                    } else {
                        Uuid::nil()
                    };
                    self.results = app.search_contacts(&self.search.lines().join(""), 0.65);
                    self.results.pop_if(|x| *x == me);
                }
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

        self.search.set_block(
            Block::default()
                .borders(Borders::BOTTOM)
                .title_bottom(Line::from(vec![
                    "── Search Users ".into(),
                    "(Enter to create) ".italic().dim(),
                ]))
                .border_style(Style::new().cyan()),
        );

        frame.render_widget(&*self.search, chunks[0]);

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
                            .style(
                                if let Some(sel) = self.selection
                                    && user.id == sel
                                {
                                    Style::new().bold().fg(Color::Cyan)
                                } else {
                                    Style::new()
                                },
                            ),
                        )
                    })
                    .collect::<Vec<Line>>(),
            )
            .scroll((self.scroll.get_position() as u16, 0)),
            res_chunks[2],
        );
        frame.render_widget(
            Paragraph::new("↑/↓: select | Enter: confirm |  Esc: cancel")
                .style(Style::default().italic().gray().dim())
                .block(Block::default().borders(Borders::TOP))
                .centered(),
            chunks[2],
        );
    }
}

use super::Popup;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState},
};
use ratatui_textarea::TextArea;
use relay_common::User;
use uuid::Uuid;

#[derive(Debug, PartialEq)]
pub enum NewGroupFocus {
    Name,
    Search,
}

pub struct NewGroupPopup {
    pub name: Box<TextArea<'static>>,
    pub search: Box<TextArea<'static>>,
    pub results: Vec<Uuid>,
    pub added: Vec<Uuid>,
    pub focus: NewGroupFocus,
    pub selection: Option<Uuid>,
    pub scroll: ScrollbarState,
}

impl Popup for NewGroupPopup {
    fn draw(&mut self, frame: &mut Frame, contacts: &[User]) {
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

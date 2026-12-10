use std::collections::HashMap;

use super::Popup;
use crate::{
    App, Screens, local_db,
    popup::{InfoPopup, contact::ContactPopup},
};
use anyhow::{Result, anyhow};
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
use relay_common::{ClientProtocol, ConnectionStatus, Conversation, Message, User};
use strum::Display;
use uuid::Uuid;

// TODO: maybe trait?
#[derive(Debug, PartialEq, Clone)]
pub enum SearchResult {
    Command(Command),
    Conversation(Conversation),
    Message(Message),
    Contact((User, relay_common::ConnectionStatus)),
}
impl SearchResult {
    pub fn len(&self) -> usize {
        match self {
            SearchResult::Command(_) => 1,
            SearchResult::Conversation(_) => 1,
            SearchResult::Message(msg) => msg.content.lines().count() + 1,
            SearchResult::Contact(_) => 1,
        }
    }

    pub fn as_line(&'_ self, cur_user: Uuid, contacts: &[User]) -> Vec<Line<'_>> {
        match self {
            SearchResult::Command(command) => vec![Line::from(command.to_string()).bold()],
            SearchResult::Conversation(conv) => {
                vec![Line::from(conv.render_name(cur_user, contacts)).bold()]
            }
            SearchResult::Message(msg) => {
                let mut v: Vec<Line<'_>> = msg
                    .content
                    .lines()
                    .map(|f| Line::from(Span::from(f)))
                    .collect();
                v.push(Line::from(""));
                v
            } // TODO: nicer formatting. perhaps highlight identified bit or smth, and truncate better
            SearchResult::Contact(user) => vec![
                // TODO: truncate to max like 3 lines around the interesting bit
                Line::from(vec![
                    Span::from(user.0.display_name.as_str()),
                    if user.0.display_name.is_empty() {
                        "@".italic().dim()
                    } else {
                        " ".into()
                    },
                    Span::from(user.0.username.as_str()).italic().dim(),
                    Span::from(" "),
                    match user.1 {
                        relay_common::ConnectionStatus::Offline => "⦾".gray(),
                        relay_common::ConnectionStatus::Online => "⦿".green(),
                    },
                ])
                .bold(),
            ],
        }
    }

    pub async fn execute(&self, popup: &mut PalettePopup, app: &mut App) -> Result<bool> {
        match self {
            Self::Command(c) => c.execute(popup, app).await,
            Self::Conversation(conv) => {
                if let Screens::Main {
                    active_conv,
                    selected_conv,
                    ..
                } = &mut app.screen
                    && app
                        .conversations
                        .iter()
                        .find(|x| x.0.id == conv.id)
                        .is_some()
                {
                    *active_conv = Some(conv.id);
                    *selected_conv = Some(conv.id);
                    app.popup = None;
                    Ok(true)
                } else {
                    Err(anyhow!("Conversation not found"))
                }
            }
            Self::Contact(c) => {
                app.popup = Some(Box::new(ContactPopup {
                    contact: c.0.clone(),
                    activity: c.1,
                    selfid: app.user.as_ref().map(|x| x.id).unwrap_or(Uuid::nil()),
                    groups: local_db::get_user_conversations(&c.0.id, app.get_db()?).await?,
                    latest_msg: {
                        let mut msgs =
                            local_db::get_latest_user_messages(&c.0.id, app.get_db()?).await?;
                        if msgs.is_empty() {
                            None
                        } else {
                            Some(msgs.swap_remove(0))
                        }
                    },
                }));
                Ok(true)
            }
            Self::Message(m) => {
                app.popup = None;
                if let Screens::Main {
                    active_conv,
                    selected_conv,
                    message_scroll,
                    msg_area,
                    highlighted,
                    ..
                } = &mut app.screen
                {
                    *active_conv = Some(m.conversation_id);
                    *highlighted = Some(m.id);
                    *selected_conv = Some(m.conversation_id);
                    *message_scroll = message_scroll.position({
                        let blank = Vec::new();
                        let msgs = app.messages.get(&m.conversation_id).unwrap_or(&blank);
                        let index = msgs
                            .iter()
                            .position(|x| x.id == m.id)
                            .unwrap_or(msgs.len().saturating_sub(1));

                        msgs.iter()
                            .take(index)
                            .map(|m| m.content.lines().count() + 2)
                            .sum::<usize>()
                            .min(
                                msgs.iter()
                                    .map(|m| m.content.lines().count() + 2)
                                    .sum::<usize>()
                                    .saturating_sub(
                                        msg_area
                                            .map(|x| x.height as usize)
                                            .unwrap_or(0)
                                            .saturating_sub(2),
                                    ),
                            )
                    });
                }
                Ok(true)
            }
        }
    }
}

impl From<Command> for SearchResult {
    fn from(c: Command) -> Self {
        Self::Command(c)
    }
}

impl From<(User, ConnectionStatus)> for SearchResult {
    fn from(u: (User, ConnectionStatus)) -> Self {
        Self::Contact(u)
    }
}
impl From<&(User, ConnectionStatus)> for SearchResult {
    fn from(u: &(User, ConnectionStatus)) -> Self {
        Self::from(u.clone())
    }
}

impl From<Conversation> for SearchResult {
    fn from(c: Conversation) -> Self {
        Self::Conversation(c)
    }
}
impl From<&Conversation> for SearchResult {
    fn from(c: &Conversation) -> Self {
        Self::from(c.clone())
    }
}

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

    fn matches(text: &str, query: &str) -> f64 {
        let score = strsim::jaro_winkler(&text.to_lowercase(), query);
        if score.is_finite() { score } else { 0.0f64 }
    }

    pub fn ranked(
        &self,
        all: &[SearchResult],
        query: &str,
        thresh: f64,
    ) -> Result<Vec<SearchResult>> {
        assert!(all.iter().all(|x| match self {
            Self::Command => matches!(x, SearchResult::Command(_)),
            Self::SearchContacts => matches!(x, SearchResult::Contact { .. }),
            Self::SearchConvs => matches!(x, SearchResult::Conversation { .. }),
            Self::SearchMsgs => matches!(x, SearchResult::Message { .. }),
        }));
        match self {
            Self::Command => Ok(Command::ranked(query, thresh)
                .into_iter()
                .map(Into::into)
                .collect()),
            _ => {
                let query = query.to_lowercase();
                if query.trim().is_empty() {
                    return Ok(all.to_vec());
                }
                let mut all: Vec<_> = all
                    .iter()
                    .map(|f| {
                        let q = query.trim();
                        let score = match f {
                            SearchResult::Conversation(c) => {
                                Self::matches(c.name.as_deref().unwrap_or(""), q)
                                    .max(
                                        c.users
                                            .iter()
                                            .map(|x| Self::matches(&x.display_name, q))
                                            .max_by(f64::total_cmp)
                                            .unwrap_or(0f64),
                                    )
                                    .max(
                                        c.users
                                            .iter()
                                            .map(|x| Self::matches(&x.username, q))
                                            .max_by(f64::total_cmp)
                                            .unwrap_or(0f64),
                                    )
                            }
                            SearchResult::Message(m) => {
                                if m.content.to_lowercase().contains(q) {
                                    1.0
                                } else {
                                    0.0
                                }
                            }
                            SearchResult::Contact(c) => Self::matches(&c.0.display_name, q)
                                .max(Self::matches(&c.0.username, q)),

                            SearchResult::Command(_) => unreachable!(),
                        };
                        (f, score)
                    })
                    .filter(|(_, score)| *score >= thresh)
                    .collect();
                all.sort_by(|a, b| b.1.total_cmp(&a.1));
                Ok(all.into_iter().map(|(com, _)| com.clone()).collect())
            }
        }
    }
}

#[derive(Debug)]
pub struct PalettePopup {
    pub text: Box<TextArea<'static>>,
    pub selection: Option<usize>,
    pub all: Vec<SearchResult>,
    pub results: Vec<SearchResult>,
    pub scroll: ScrollbarState,
    pub mode: CommandMode,
    pub cur_user: Uuid,
}

#[async_trait(?Send)]
impl Popup for PalettePopup {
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
                    .iter()
                    .map(|s| s.len())
                    .sum::<usize>()
                    .saturating_sub(res_chunks[2].height as usize)
                    .max(1),
            )
            .viewport_content_length(res_chunks[2].height as usize);
        if let Some(sel) = &self.selection {
            let sel_pos: usize = self.results.iter().take(*sel).map(|s| s.len()).sum();
            if sel_pos < self.scroll.get_position() {
                self.scroll = self.scroll.position(sel_pos);
            } else if sel_pos
                + self
                    .results
                    .get(*sel)
                    .map(|a| a.len())
                    .unwrap_or(0)
                    .min(res_chunks[2].height as usize)
                >= self.scroll.get_position() + (res_chunks[2].height as usize)
            {
                self.scroll = self.scroll.position(
                    (sel_pos
                        + self
                            .results
                            .get(*sel)
                            .map(|a| a.len())
                            .unwrap_or(0)
                            .min(res_chunks[2].height as usize))
                        - (res_chunks[2].height as usize),
                );
            }
        };

        self.scroll = self.scroll.position(
            self.scroll.get_position().min(
                self.results
                    .iter()
                    .map(|x| x.len())
                    .sum::<usize>()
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
                    .flat_map(|comm| {
                        comm.as_line(self.cur_user, contacts)
                            .into_iter()
                            .map(|x| {
                                x.fg(
                                    if let Some(sel) = &self.selection
                                        && self.results.iter().position(|x| x == comm) == Some(*sel)
                                    {
                                        self.mode.to_colour()
                                        // Color::Cyan
                                    } else {
                                        Color::Reset
                                    },
                                )
                            })
                            .collect::<Vec<Line>>()
                    })
                    .collect::<Vec<Line>>(),
            )
            .scroll((self.scroll.get_position() as u16, 0)),
            res_chunks[2],
        );
        frame.render_widget(
            Paragraph::new("Enter: select | ↑/↓: navigate | Esc: close")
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
                    if let Some(sel) = &mut self.selection {
                        *sel = sel.saturating_sub(1);
                    } else {
                        self.selection = Some(0usize);
                    }
                }
                KeyCode::Down => {
                    if let Some(sel) = &mut self.selection {
                        *sel = (*sel + 1).min(self.results.len().saturating_sub(1));
                    } else {
                        self.selection = Some(0usize);
                    }
                }
                KeyCode::Enter => {
                    if let Some(ind) = self.selection
                        && ind < self.results.len()
                        && let sel = self.results.swap_remove(ind)
                    {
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
                    self.all = match self.mode {
                        CommandMode::SearchContacts => {
                            if let Some(u) = &app.user {
                                app.contacts
                                    .iter()
                                    .filter_map(|x| {
                                        if *x.0 != u.id {
                                            Some(
                                                (
                                                    x.1.clone(),
                                                    if app.online_users.contains(x.0) {
                                                        relay_common::ConnectionStatus::Online
                                                    } else {
                                                        relay_common::ConnectionStatus::Offline
                                                    },
                                                )
                                                    .into(),
                                            )
                                        } else {
                                            None
                                        }
                                    })
                                    .collect()
                            } else {
                                Vec::new()
                            }
                        }
                        CommandMode::SearchConvs => {
                            app.conversations.iter().map(|x| (&x.0).into()).collect()
                        }
                        CommandMode::SearchMsgs => app
                            .messages
                            .values()
                            .flatten()
                            .cloned()
                            .map(SearchResult::Message)
                            .collect(),

                        CommandMode::Command => unreachable!(),
                    };
                    self.results = self.all.clone();
                    self.selection = Some(0);
                }
                KeyCode::Backspace
                    if self.text.lines()[0].trim().is_empty()
                        && self.mode != CommandMode::Command =>
                {
                    self.mode = CommandMode::Command;
                    self.all = Command::all().into_iter().map(Into::into).collect();
                    self.results = self.all.clone();
                    self.selection = Some(0);
                }
                _ => {
                    self.text.input(event);
                    self.results = self.mode.ranked(&self.all, &self.text.lines()[0], 0.65)?;
                    self.selection = Some(0);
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
                    .filter_map(|a| if *a.0 == me { None } else { Some(*a.0) })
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
                    .filter_map(|a| if *a.0 == me { None } else { Some(*a.0) })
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
                if let Some(user) = &app.user {
                    palette.mode = CommandMode::SearchContacts;
                    palette.all = app
                        .contacts
                        .iter()
                        .filter_map(|x| {
                            if *x.0 != user.id {
                                Some(SearchResult::from((
                                    x.1.clone(),
                                    if app.online_users.contains(x.0) {
                                        relay_common::ConnectionStatus::Online
                                    } else {
                                        relay_common::ConnectionStatus::Offline
                                    },
                                )))
                            } else {
                                None
                            }
                        })
                        .collect();
                    palette.results = palette.all.clone();
                    palette.selection = Some(0);
                    palette.text.clear();
                }
                Ok(false)
            }
            Command::SearchConvs => {
                palette.mode = CommandMode::SearchConvs;
                palette.all = app.conversations.iter().map(|x| (&x.0).into()).collect();
                palette.results = palette.all.clone();
                palette.selection = Some(0);
                palette.text.clear();
                Ok(false)
            }
            Command::SearchMsgs => {
                palette.mode = CommandMode::SearchMsgs;
                palette.all = app
                    .messages
                    .values()
                    .flatten()
                    .cloned()
                    .map(SearchResult::Message)
                    .collect();
                palette.results = palette.all.clone();
                palette.selection = Some(0);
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

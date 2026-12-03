use async_trait::async_trait;
use crossterm::event::{Event, KeyCode};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
    style::{Color, Style, Stylize},
    symbols,
    text::Line,
    widgets::{Block, Borders, Clear, Paragraph},
};
use relay_common::{ClientProtocol, Conversation, ConversationType, Message, User};

use crate::{App, Screens};

use super::Popup;
use anyhow::Result;

#[derive(Debug)]
pub struct ContactPopup {
    pub contact: User,
    pub latest_msg: Option<Message>,
    pub groups: Vec<Conversation>,
}

#[async_trait(?Send)]
impl Popup for ContactPopup {
    async fn handle_event(&mut self, event: Event, app: &mut App) -> Result<bool> {
        if let Event::Key(k) = event
            && k.is_press()
        {
            match k.code {
                KeyCode::Esc => {
                    app.popup = None;
                    return Ok(true);
                }
                KeyCode::Enter
                    if let Screens::Main {
                        active_conv,
                        selected_conv,
                        ..
                    } = &mut app.screen =>
                {
                    if let Some(conv) = app.conversations.iter().find(|conv| {
                        conv.0.conversation_type == ConversationType::DM
                            && conv.0.users.len() == 2
                            && conv.0.users.iter().any(|c| c.id == self.contact.id)
                    }) {
                        *active_conv = Some(conv.0.id);
                        *selected_conv = Some(conv.0.id);
                    } else {
                        if let Some(user) = &app.user {
                            app.tx
                                .send(ClientProtocol::CreateConversation {
                                    users: vec![self.contact.id, user.id],
                                    name: None,
                                    mode: ConversationType::DM,
                                })
                                .await?;
                            app.popup = None;
                            return Ok(true);
                        }
                    }
                    app.popup = None;
                    return Ok(true);
                }
                KeyCode::Char('y') => todo!(),
                _ => {}
            }
        }
        Ok(false)
    }

    fn draw(&mut self, frame: &mut Frame, _contacts: &[User]) {
        let area = frame
            .area()
            .centered(super::POPUP_SIZE.0, super::POPUP_SIZE.1);
        frame.render_widget(Clear, area);

        let block = Block::default()
            .title(" Contact View ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::LightRed)) // TODO-future: custom colours
            .style(Style::default().bg(Color::Black));
        let inner = block.inner(area);

        frame.render_widget(block, area);
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Fill(1),
                Constraint::Length(2),
            ])
            .split(inner);

        frame.render_widget(
            Paragraph::new(Line::from(vec![
                self.contact
                    .display_name
                    .clone()
                    .bold()
                    .light_red()
                    .underlined(), //TODO maybe nicer styling/big text?
                " ".into(),
                format!("(@{})", self.contact.username)
                    .italic()
                    .dim()
                    .light_red(),
            ]))
            .centered()
            .style(Style::default().bg(Color::Black)),
            chunks[0],
        );

        let main_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(chunks[2]);

        let mut groups = vec![Line::from("Shared Groups").bold()];
        for group in &self.groups {
            groups.push(Line::from(
                group
                    .name
                    .clone()
                    // TODO: Verify why a blank row is appearing; likely dm formatting
                    .and_then(|x| if x.is_empty() { None } else { Some(x) })
                    .unwrap_or(
                        group
                            .users
                            .iter()
                            .take(2)
                            .map(|x| {
                                let y = x.display_name.trim();
                                if y.is_empty() { x.username.trim() } else { y }
                            })
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
            )); // TODO: better group name formatting
        }

        frame.render_widget(Block::default().borders(Borders::TOP), chunks[1]);

        frame.render_widget(Paragraph::new("Latest Message"), main_chunks[0]);
        frame.render_widget(Paragraph::new(groups), main_chunks[1]);
        frame.render_widget(
            Paragraph::new("Enter: Message | Y: Edit | Esc: Close")
                .centered()
                .block(Block::default().borders(Borders::TOP))
                .style(
                    Style::default()
                        .italic()
                        .fg(Color::Gray)
                        .dim()
                        .bg(Color::Black),
                ),
            chunks[3],
        );
    }
}

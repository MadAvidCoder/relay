use async_trait::async_trait;
use crossterm::event::{Event, KeyCode};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
    style::{Color, Style},
    widgets::{Block, Borders, Clear, Paragraph},
};
use relay_common::{Conversation, User};

use crate::App;

use super::Popup;
use anyhow::Result;

#[derive(Debug)]
pub struct InfoPopup {
    pub title: String,
    pub message: String,
    pub colour: Color,
}

#[async_trait(?Send)]
impl Popup for InfoPopup {
    async fn handle_event(&mut self, event: Event, app: &mut App) -> Result<bool> {
        if let Event::Key(k) = event
            && k.is_press()
            && (k.code == KeyCode::Char(' ') || k.code == KeyCode::Enter)
        {
            app.popup = None;
            return Ok(true);
        }
        Ok(false)
    }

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
            .title(format!(" {} ", self.title))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.colour))
            .style(Style::default().bg(Color::Black));
        let inner = block.inner(area);

        frame.render_widget(block, area);
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(1), Constraint::Length(1)])
            .split(inner);

        frame.render_widget(
            Paragraph::new(self.message.as_str())
                .centered()
                .style(Style::default().bg(Color::Black)),
            chunks[0],
        );
        frame.render_widget(
            Paragraph::new("Press Space or Enter to close")
                .centered()
                .style(Style::default().italic().fg(Color::Gray).bg(Color::Black)),
            chunks[1],
        );
    }
}

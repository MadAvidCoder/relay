use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
    style::{Color, Style},
    widgets::{Block, Borders, Clear, Paragraph},
};
use relay_common::User;

use super::Popup;

pub struct InfoPopup {
    pub title: String,
    pub message: String,
    pub colour: Color,
}

impl Popup for InfoPopup {
    // Close on enter & spc as well?

    fn draw(&mut self, frame: &mut Frame, _contacts: &[User]) {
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

pub mod info;
pub mod new_dm;
pub mod new_group;
pub mod palette;

use ratatui::{Frame, layout::Constraint};
use relay_common::User;

pub use {info::InfoPopup, new_dm::NewDMPopup, new_group::NewGroupPopup, palette::PalettePopup};

pub const POPUP_SIZE: (Constraint, Constraint) =
    (Constraint::Percentage(50), Constraint::Length(12));

pub enum Popup {
    Info(InfoPopup),
    CommandPalette(PalettePopup),
    NewGroup(NewGroupPopup),
    NewDM(NewDMPopup),
}

impl Popup {
    pub fn draw(&mut self, frame: &mut Frame, contacts: &[User]) {
        match self {
            Popup::Info(i) => i.draw(frame),
            Popup::CommandPalette(c) => c.draw(frame),
            Popup::NewGroup(g) => g.draw(frame, contacts),
            Popup::NewDM(d) => d.draw(frame, contacts),
        }
    }
}

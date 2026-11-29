pub mod info;
pub mod new_dm;
pub mod new_group;
pub mod palette;

use ratatui::{Frame, layout::Constraint};
use relay_common::User;

pub use {info::InfoPopup, new_dm::NewDMPopup, new_group::NewGroupPopup, palette::PalettePopup};

pub const POPUP_SIZE: (Constraint, Constraint) =
    (Constraint::Percentage(50), Constraint::Length(12));

pub trait Popup {
    fn draw(&mut self, frame: &mut Frame, contacts: &[User]) {}
}

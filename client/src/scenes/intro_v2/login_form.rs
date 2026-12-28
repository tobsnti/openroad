//! The markers of the login form, which `login_window` builds from the
//! player's data, and the style of the intro's main buttons.

use bevy::prelude::*;

use crate::plugins::ui_v2::style::ImageButtonStyle;

use super::assets::IntroV2Assets;

/// Root marker of the login form screen.
#[derive(Component, Default, Clone)]
pub struct LoginFormRoot;

/// Marker on the username `EditableText`.
#[derive(Component, Default, Clone)]
pub struct IdInput;

/// Marker on the password `EditableText`.
#[derive(Component, Default, Clone)]
pub struct PwInput;

/// Marker on the text showing the currently selected shard's name.
#[derive(Component, Default, Clone)]
pub struct ShardNameText;

#[derive(Component, Default, Clone)]
pub struct ConnectButton;

#[derive(Component, Default, Clone)]
pub struct ExitButton;

#[derive(Component, Default, Clone)]
pub struct ServerListButton;

/// Style of the intro's main buttons (Connect, Start, ...). These are the two
/// buttons that actually go disabled today — `net.rs` disables Connect while a
/// login request is in flight, `character_select.rs` disables Start while the
/// join is pending — so this is the call site that has to carry `disable`.
pub fn main_button_style(assets: &IntroV2Assets) -> ImageButtonStyle {
    ImageButtonStyle {
        normal: assets.button.clone(),
        hover: assets.button_focus.clone(),
        press: assets.button_press.clone(),
        disable: assets.button_disable.clone(),
    }
}

use serde_derive::Deserialize;

#[derive(Deserialize)]
pub(crate) struct SceneSettings {
    pub intro_location: String,
    pub char_select_location: String,
    pub startup: String,
    /// The loading picture fades out into the world (`game_scene::lift`)
    /// instead of going in one frame, and the names over the heads fade in
    /// and out (`hud::nameplates`).
    ///
    /// **Stated deviation (ADR 0009):** the original deletes its loading
    /// screen at once [F OpenVSRO, e404152d5: CPSMission::UpdateLoadingProgress]
    /// and draws a name whole or not at all
    /// [F OpenVSRO, e404152d5: CICharactor::DrawNameLabels]; `false` gives
    /// both back.
    #[serde(default = "default_true")]
    pub soft_transitions: bool,
    /// The creation shows the character from crown to toe between its two bars.
    ///
    /// **Stated deviation (ADR 0009):** the original's camera stands nearer, and
    /// its upper bar covers the crown [F OpenVSRO, e404152d5]; `false` gives that
    /// back.
    #[serde(default = "default_true")]
    pub whole_figure: bool,
    /// The character of the creation has the round shadow of the game, where
    /// `graphics.shadows.circle` is on.
    ///
    /// **Stated deviation (ADR 0009):** the original draws it without one
    /// [F OpenVSRO, e404152d5]; `false` gives that back.
    #[serde(default = "default_true")]
    pub creation_shadow: bool,
    /// What the login has to say, as a wrong password, stands under its window.
    ///
    /// **Stated deviation (ADR 0009):** the original writes it into the lower
    /// left corner, far from where the player looks [F OpenVSRO, e404152d5];
    /// `false` gives that back.
    #[serde(default = "default_true")]
    pub notice_at_login: bool,
}

impl Default for SceneSettings {
    fn default() -> Self {
        Self {
            // Empty means "whatever your own config/option.txt names" — the
            // cutscene is read from your Media.pk2 at startup, so there is no
            // name for us to default to that is better than the client's own.
            intro_location: String::new(),
            char_select_location: String::from("constantinople"),
            startup: String::from("world"),
            soft_transitions: true,
            whole_figure: true,
            creation_shadow: true,
            notice_at_login: true,
        }
    }
}

fn default_true() -> bool {
    true
}

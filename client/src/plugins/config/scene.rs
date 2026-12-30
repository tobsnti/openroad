use serde_derive::Deserialize;

#[derive(Deserialize)]
pub(crate) struct SceneSettings {
    pub intro_location: String,
    pub char_select_location: String,
    pub startup: String,
    /// The loading picture fades out into the world (`game_scene::lift`)
    /// instead of going in one frame.
    ///
    /// **Stated deviation (ADR 0009):** the original deletes its loading
    /// screen at once [F OpenVSRO, e404152d5: CPSMission::UpdateLoadingProgress];
    /// `false` gives that back.
    #[serde(default = "default_true")]
    pub soft_transitions: bool,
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
        }
    }
}

fn default_true() -> bool {
    true
}

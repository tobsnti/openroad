//! HUD behaviour knobs.

use serde::Deserialize;

/// Where a party member's 28x28 portrait comes from.
///
/// The original leaves this genuinely unresolved: all three
/// `CIFStaticWithPictureClip` portrait controls carry `DDJ=""`, so the art is
/// picked in code. Decoding the candidate art settles
/// what it is *not* — `pt_face.ddj` is a flat opaque
/// black 28x28 plate, `qpt_face.ddj` an opaque black disc, `pt_no_face.ddj` a
/// translucent placeholder and the `qpt_face_faraway_*` family an opacity
/// ladder of one blue disc. None of them is a face, so they are the backdrop
/// and the status tint; the face itself has to be looked up per member.
#[derive(Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PartyPortraitSource {
    /// Resolve `characterdata`'s own icon column from the member's `model_id`
    /// (`CharacterDataRow::icon_path`). Data-derived, so it needs no guess.
    #[default]
    Icon,
    /// Pick the race/gender art from the model id instead. Cheaper and always
    /// available, but which variant belongs to which race is inference.
    Race,
    /// Draw the backdrop plate only.
    None,
}

/// Party-surface knobs. Every one of these is a **stated deviation** from the
/// original — see each field.
#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct PartySettings {
    /// Interpolate member HP/MP bars from the vitals of members who happen to
    /// be spawned nearby, instead of the wire's own 10 % steps.
    ///
    /// Off by default because the coarseness is the original's: the party wire
    /// packs both bars into one byte's nibbles, so a member's HP is only ever
    /// known to the nearest 10 % and the roster gauges genuinely have 11
    /// levels. Smoothing looks better and is strictly more information than the
    /// party packet carries, which is why it is opt-in rather than the default.
    pub smooth_vitals: bool,
    /// Show each member's two mastery icons in the roster of the party window.
    ///
    /// The original's party window has no control for them; its quick board and
    /// the match-board's join-request dialog draw them, and ours do so whatever
    /// this says. The ids are on the wire (0x3065's records carry both), so this
    /// is an addition, not an invention.
    pub show_masteries: bool,
    /// Which portrait source to use. See [`PartyPortraitSource`].
    pub portrait_source: PartyPortraitSource,
    /// `AARRGGBB` tint for the match-board row of the party you are in.
    ///
    /// Ours, not the original's: no vanilla source names a colour for "your own
    /// entry", and the board has no such concept in its data at all. Parsed
    /// with the shared [`parse_argb`](crate::plugins::config::chat::parse_argb)
    /// like every other configurable colour here; a malformed value falls back
    /// to the default with a warning rather than failing the config.
    pub own_party_color: String,
}

impl Default for PartySettings {
    fn default() -> Self {
        Self {
            smooth_vitals: false,
            // On by default: it is what was asked for, and the data is free.
            show_masteries: true,
            portrait_source: PartyPortraitSource::default(),
            own_party_color: "FF7FB2FF".into(),
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct HudSettings {
    /// Lay the skill window's board out from skilldata's native grid columns
    /// (57-60: UI_SkillTab/Page/Column/Row — the exact vanilla placement).
    /// Off falls back to the derived layout (skillgroup.txt rows + mastery
    /// levels), kept as the escape hatch while the native grid soaks.
    pub skill_window_native_grid: bool,
    /// Vitals percentage under which the mini-info's animated low-HP/MP
    /// warning overlays (`ifplayerminiinfo.txt` ids 77/78) light up, 30 as in the
    /// original; `0` switches the warning off. The original starts without it
    /// [F OpenVSRO, e404152d5].
    pub low_vitals_caution_percent: u8,
    /// Beep (`UI / SND_WARNING`) when HP or MP falls to
    /// [`Self::low_vitals_caution_percent`], once per drop. This
    /// switch only turns off the sound, for whoever wants the overlays.
    pub low_vitals_caution_sound: bool,
    /// Seconds the name of a part of the world stays up when the player comes
    /// into it, 3 in the original [F OpenVSRO, e404152d5]; `0` disables it.
    pub region_banner_seconds: f32,
    /// Seconds a `CIFNotify` toast stays up, the last two of them fading out:
    /// 7 in the original [F OpenVSRO, e404152d5: CIFNotify::ShowNotification,
    /// CIFNotify::UpdateChildrenAndOrder]. The resinfo has no timer field;
    /// `0` disables toasts.
    pub toast_seconds: f32,
    /// The uniform multiplier applied to every HUD surface's transcribed
    /// geometry. **Not** a value from the original: vanilla authors its rects
    /// in a fixed 1:1 window space sized for 1024x768-era screens, so a
    /// verbatim transcription is unreadably small on a modern display
    /// (`plugins::hud::scale`). 1.5 is what the whole HUD was built against;
    /// raise it on a HiDPI screen, set it to 1.0 for the original's own pixel
    /// sizes. Must be finite and > 0 or it is refused with a warning. A change
    /// while the game runs applies at once, through `UiScale`. A window too
    /// small for 800x600 pixels of the original at this scale has a smaller one.
    pub hud_scale: f32,
    /// Restore the original's warning tint. The original gives
    /// `GDR_WARNING_WND` the byte-identical `Color` of `GDR_UPDATE_QUEST_INFO`
    /// (`255,119,119,251`), i.e. no severity signal at all; we default to a
    /// distinct amber for accessibility.
    pub toast_original_warning_color: bool,
    /// Hide the mini-info's stat-up (`+`) button entirely while there is
    /// nothing to spend, instead of drawing it greyed.
    ///
    /// **A stated deviation, and the default.** The original draws it always:
    /// `GDR_PMI_BTN_STATUP` carries `Style=0` while all fifteen
    /// conditionally-drawn decorations of that tree carry `Style=64`,
    /// and it ships a `_disable` art variant for exactly
    /// this state. We hide it because a permanently
    /// greyed button is a control that is almost never actionable — the wallet
    /// is empty for every minute between level-ups — and a `+` that appears
    /// only when there is something to spend is itself the notification.
    /// Set `false` for the original's greyed button.
    ///
    /// This does **not** touch the character window's own `+STR`/`+INT`
    /// buttons: that window exists to spend points, and hiding them there
    /// would remove the affordance rather than declutter it.
    pub hide_statup_when_empty: bool,
    /// Milliseconds per frame of the animated item-icon overlays
    /// (`icon/item/etc/icon_edge_*.ddj` — the sweep on Seal-grade and Nasrun
    /// items, and the summoned-COS marker), or none for the `Speed` of their
    /// controls in `assets/ui/layout/or_slot.txt`.
    ///
    /// A knob because the archive does not fix the cadence: **no resinfo
    /// control references these sheets**, so the original's lives in its code
    /// and is unrecoverable. Lower is faster; `0` freezes on frame 0.
    pub icon_effect_frame_ms: Option<f32>,
    /// Seconds the quickslot arm indicator (`ub_slot_arrow.ddj`) stays at full
    /// opacity after a slot is used, before it fades out and the slot disarms.
    ///
    /// The original shows the ring (`GDR_QS_INIDCTION`) when a key uses a slot
    /// and fades it out from that moment, linearly over 4 s, with no hold
    /// [F OpenVSRO, e404152d5: CIFUnderBar::ShowQuickSlotHighlight,
    /// CTextBoard::SetFadeElapsed]. `0` disarms as soon as the fade completes;
    /// a negative value keeps the ring.
    pub quickslot_arm_hold_seconds: f32,
    /// Seconds the arm indicator takes to fade out once
    /// [`Self::quickslot_arm_hold_seconds`] has elapsed: 4 in the original (see
    /// there). `0` makes it vanish instantly at the end of the hold.
    pub quickslot_arm_fade_seconds: f32,
    /// Windows fade in when they open and out when they close
    /// (`sro_ui::windows::WindowFades`). The original's appear and vanish at
    /// once, which off gives back; on is what was asked for.
    pub window_fades: bool,
    /// The bars of the target and of the members of the party glide to a new value
    /// too, and what is lost stays pale for a moment. In the original only the own
    /// bars and those of the pets do.
    pub gauge_glide: bool,
    /// The target window says the life of the target in percent, where the
    /// client knows it. The original has the bar alone.
    pub target_percent: bool,
    /// The time left of what works on the player stands as a short number under its icon
    /// (`hud::magic_state_board`). The original has the gauge alone.
    pub buff_time: bool,
    /// Every slot with an enhanced item says its `+N` (`hud::slot::SlotPlus`). The original
    /// says it in the tooltip alone.
    pub item_plus: bool,
    /// The titles of the stalls that cover each other move apart, and farther ones are smaller
    /// (`hud::nameplates`). The original's lie over each other.
    pub spread_stall_titles: bool,
    /// A right click on the world map puts a flag of the player's own on both maps, and a place
    /// in the chat can be clicked (`hud::own_mark`). The original has no such thing.
    pub own_mark: bool,
    /// Shift and a click on an item of the bag write its name into the chat, and such a name in
    /// the chat shows the tooltip of the item (`hud::chat::links`). The original has neither.
    pub item_links: bool,
    /// A window that is let go within 8 pixels of the edge of the screen or of another
    /// window goes onto it, unless Shift is held (`hud::window_positions`). The original's
    /// stays where it is, which off gives back.
    pub window_snap: bool,
    /// Ctrl and a right-click lock an item of the bag, which then cannot be sold, dropped,
    /// taken apart or put into the stall (`hud::inventory::locks`). The original has no locks.
    pub item_locks: bool,
    /// A left click anywhere in a window brings it to the front (`hud::window_order`). In
    /// the original only its title bar does, which off gives back.
    pub raise_on_click: bool,
    /// The box of the dead says what struck last, and how hard (`hud::death`). The original's
    /// does not.
    pub last_hit_told: bool,
    /// A button in the title bar of the bag tidies it (`hud::inventory::tidy`). The original has
    /// none.
    pub bag_sort: bool,
    /// A field in the bag and in the storage: what does not match the words in it is shaded
    /// (`hud::item_search`). The original has none.
    pub item_search: bool,
    /// A picture of the interface that is drawn larger than it is keeps its edges
    /// (`plugins::sharp_pictures`). Off is the plain linear smoothing.
    pub sharp_pictures: bool,
    /// The edge of the picture turns red while less than 30 % of the own life is left
    /// (`hud::life_edge`). The original has the warning on the panel of the player alone.
    pub low_life_edge: bool,
    /// A skill on the underbar is blue while the MP do not reach for it, and dark while the
    /// character holds another weapon. The original tells it only after the press.
    pub slot_shows_lack: bool,
    /// The title of the bag says how many of its places are taken, and a dot lies on what came
    /// in until the pointer was over it (`hud::inventory::news`). The original has neither.
    pub bag_news: bool,
    /// Party-surface knobs. See [`PartySettings`].
    pub party: PartySettings,
}

impl Default for HudSettings {
    fn default() -> Self {
        Self {
            skill_window_native_grid: true,
            low_vitals_caution_percent: 30,
            low_vitals_caution_sound: true,
            region_banner_seconds: 3.0,
            toast_seconds: 7.0,
            hud_scale: crate::plugins::hud::scale::DEFAULT_HUD_SCALE,
            toast_original_warning_color: false,
            hide_statup_when_empty: true,
            icon_effect_frame_ms: None,
            quickslot_arm_hold_seconds: 0.0,
            quickslot_arm_fade_seconds: 4.0,
            window_fades: true,
            gauge_glide: true,
            target_percent: true,
            buff_time: true,
            item_plus: true,
            spread_stall_titles: true,
            own_mark: true,
            item_links: true,
            window_snap: true,
            item_locks: true,
            raise_on_click: true,
            last_hit_told: true,
            bag_sort: true,
            item_search: true,
            sharp_pictures: true,
            low_life_edge: true,
            slot_shows_lack: true,
            bag_news: true,
            party: PartySettings::default(),
        }
    }
}

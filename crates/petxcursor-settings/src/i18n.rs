use petxcursor_core::clips::ClipId;
use petxcursor_core::config::{Language, ResolvedLanguage};
use petxcursor_core::state_machine::PetAction;
use petxcursor_core::Direction8;
use petxcursor_platform::detect_system_language_is_zh;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub fn resolve(pref: Language) -> Self {
        match pref.resolve_with_system(detect_system_language_is_zh()) {
            ResolvedLanguage::Zh => Self::Zh,
            ResolvedLanguage::En => Self::En,
        }
    }

    #[inline]
    pub const fn is_zh(self) -> bool {
        matches!(self, Self::Zh)
    }

    #[inline]
    pub const fn t(self, zh: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::Zh => zh,
            Self::En => en,
        }
    }
}

/// Returns a concise, studio-style bilingual label for all 16 procedural animation clips.
pub const fn clip_label(clip: ClipId, lang: Lang) -> &'static str {
    match (clip, lang) {
        (ClipId::Idle, Lang::Zh) => "待机",
        (ClipId::Idle, Lang::En) => "Idle",
        (ClipId::Walk, Lang::Zh) => "行走",
        (ClipId::Walk, Lang::En) => "Walk",
        (ClipId::Run, Lang::Zh) => "奔跑",
        (ClipId::Run, Lang::En) => "Run",
        (ClipId::Sit, Lang::Zh) => "坐下",
        (ClipId::Sit, Lang::En) => "Sit",
        (ClipId::Loading, Lang::Zh) => "加载",
        (ClipId::Loading, Lang::En) => "Loading",
        (ClipId::LieDown, Lang::Zh) => "趴下",
        (ClipId::LieDown, Lang::En) => "Lie down",
        (ClipId::Sleep, Lang::Zh) => "睡觉",
        (ClipId::Sleep, Lang::En) => "Sleep",
        (ClipId::Wake, Lang::Zh) => "醒来",
        (ClipId::Wake, Lang::En) => "Wake up",
        (ClipId::PawLeft, Lang::Zh) => "左拍爪",
        (ClipId::PawLeft, Lang::En) => "Left paw",
        (ClipId::PawRight, Lang::Zh) => "右拍爪",
        (ClipId::PawRight, Lang::En) => "Right paw",
        (ClipId::PawBoth, Lang::Zh) => "双爪拍",
        (ClipId::PawBoth, Lang::En) => "Both paws",
        (ClipId::SpinFall, Lang::Zh) => "旋转摔倒",
        (ClipId::SpinFall, Lang::En) => "Spin and fall",
        (ClipId::Purr360, Lang::Zh) => "呼噜转圈",
        (ClipId::Purr360, Lang::En) => "Purr and turn",
        (ClipId::Stretch, Lang::Zh) => "伸懒腰",
        (ClipId::Stretch, Lang::En) => "Stretch",
        (ClipId::Meow, Lang::Zh) => "喵叫",
        (ClipId::Meow, Lang::En) => "Meow",
        (ClipId::Roll, Lang::Zh) => "翻滚",
        (ClipId::Roll, Lang::En) => "Roll",
    }
}

/// Returns a coat-aware studio label for all 16 clips (showing dog wording for `皮蛋`).
pub const fn clip_label_for_coat(clip: ClipId, lang: Lang, is_shiba: bool) -> &'static str {
    if is_shiba {
        match (clip, lang) {
            (ClipId::Meow, Lang::Zh) => "汪叫",
            (ClipId::Meow, Lang::En) => "Woof",
            (ClipId::Purr360, Lang::Zh) => "欢快转圈",
            (ClipId::Purr360, Lang::En) => "Happy turn",
            _ => clip_label(clip, lang),
        }
    } else {
        clip_label(clip, lang)
    }
}

/// Returns a bilingual human-readable label for a `PetAction`.
pub const fn action_label(action: PetAction, lang: Lang) -> &'static str {
    match (action, lang) {
        (PetAction::Idle, Lang::Zh) => "待机",
        (PetAction::Idle, Lang::En) => "Idle",
        (PetAction::Walk, Lang::Zh) => "行走",
        (PetAction::Walk, Lang::En) => "Walk",
        (PetAction::Run, Lang::Zh) => "奔跑",
        (PetAction::Run, Lang::En) => "Run",
        (PetAction::Sit, Lang::Zh) => "坐下",
        (PetAction::Sit, Lang::En) => "Sit",
        (PetAction::Loading, Lang::Zh) => "加载",
        (PetAction::Loading, Lang::En) => "Loading",
        (PetAction::Stretch, Lang::Zh) => "伸懒腰",
        (PetAction::Stretch, Lang::En) => "Stretch",
        (PetAction::LieDown, Lang::Zh) => "趴下",
        (PetAction::LieDown, Lang::En) => "Lie down",
        (PetAction::Sleep, Lang::Zh) => "睡觉",
        (PetAction::Sleep, Lang::En) => "Sleep",
        (PetAction::Wake, Lang::Zh) => "醒来",
        (PetAction::Wake, Lang::En) => "Wake up",
        (PetAction::PawLeft, Lang::Zh) => "左拍爪",
        (PetAction::PawLeft, Lang::En) => "Left paw",
        (PetAction::PawRight, Lang::Zh) => "右拍爪",
        (PetAction::PawRight, Lang::En) => "Right paw",
        (PetAction::PawBoth, Lang::Zh) => "双爪拍",
        (PetAction::PawBoth, Lang::En) => "Both paws",
        (PetAction::Drag, Lang::Zh) => "拖动",
        (PetAction::Drag, Lang::En) => "Drag",
        (PetAction::Roll, Lang::Zh) => "翻滚",
        (PetAction::Roll, Lang::En) => "Roll",
        (PetAction::Purr, Lang::Zh) => "呼噜",
        (PetAction::Purr, Lang::En) => "Purr",
        (PetAction::Fall, Lang::Zh) => "摔倒",
        (PetAction::Fall, Lang::En) => "Spin and fall",
        (PetAction::Meow, Lang::Zh) => "喵叫",
        (PetAction::Meow, Lang::En) => "Meow",
    }
}

/// Returns a compact compass direction label for accessibility tooltips.
pub const fn direction_short_label(dir: Direction8, lang: Lang) -> &'static str {
    match (dir, lang) {
        (Direction8::North, Lang::Zh) => "北",
        (Direction8::North, Lang::En) => "N",
        (Direction8::NorthEast, Lang::Zh) => "东北",
        (Direction8::NorthEast, Lang::En) => "NE",
        (Direction8::East, Lang::Zh) => "东",
        (Direction8::East, Lang::En) => "E",
        (Direction8::SouthEast, Lang::Zh) => "东南",
        (Direction8::SouthEast, Lang::En) => "SE",
        (Direction8::South, Lang::Zh) => "南",
        (Direction8::South, Lang::En) => "S",
        (Direction8::SouthWest, Lang::Zh) => "西南",
        (Direction8::SouthWest, Lang::En) => "SW",
        (Direction8::West, Lang::Zh) => "西",
        (Direction8::West, Lang::En) => "W",
        (Direction8::NorthWest, Lang::Zh) => "西北",
        (Direction8::NorthWest, Lang::En) => "NW",
    }
}

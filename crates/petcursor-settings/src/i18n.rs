use petcursor_core::config::Language;
use petcursor_core::state_machine::PetAction;
use petcursor_core::Direction8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub fn resolve(pref: Language) -> Self {
        match pref {
            Language::ZhCn => Self::Zh,
            Language::EnUs => Self::En,
            Language::Auto => detect_system_lang(),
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

fn detect_system_lang() -> Lang {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(var) {
            let lower = val.to_ascii_lowercase();
            if lower.starts_with("zh") {
                return Lang::Zh;
            }
            if lower.starts_with("en") {
                return Lang::En;
            }
        }
    }
    Lang::Zh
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
        (PetAction::Stretch, Lang::Zh) => "伸懒腰",
        (PetAction::Stretch, Lang::En) => "Stretch",
        (PetAction::LieDown, Lang::Zh) => "趴下",
        (PetAction::LieDown, Lang::En) => "Lie Down",
        (PetAction::Sleep, Lang::Zh) => "睡觉",
        (PetAction::Sleep, Lang::En) => "Sleep",
        (PetAction::Wake, Lang::Zh) => "惊醒",
        (PetAction::Wake, Lang::En) => "Wake",
        (PetAction::PawLeft, Lang::Zh) => "左拍爪",
        (PetAction::PawLeft, Lang::En) => "Paw L",
        (PetAction::PawRight, Lang::Zh) => "右拍爪",
        (PetAction::PawRight, Lang::En) => "Paw R",
        (PetAction::PawBoth, Lang::Zh) => "双爪拍",
        (PetAction::PawBoth, Lang::En) => "Paw Both",
        (PetAction::Drag, Lang::Zh) => "拖动",
        (PetAction::Drag, Lang::En) => "Drag",
        (PetAction::Roll, Lang::Zh) => "打滚",
        (PetAction::Roll, Lang::En) => "Roll",
        (PetAction::Purr, Lang::Zh) => "呼噜",
        (PetAction::Purr, Lang::En) => "Purr",
        (PetAction::Fall, Lang::Zh) => "晕倒",
        (PetAction::Fall, Lang::En) => "Fall",
        (PetAction::Meow, Lang::Zh) => "喵叫",
        (PetAction::Meow, Lang::En) => "Meow",
    }
}

/// Returns a compact compass direction label for the 8-direction pad.
pub const fn direction_short_label(dir: Direction8, lang: Lang) -> &'static str {
    match (dir, lang) {
        (Direction8::North, Lang::Zh) => "北 N",
        (Direction8::North, Lang::En) => "N",
        (Direction8::NorthEast, Lang::Zh) => "东北",
        (Direction8::NorthEast, Lang::En) => "NE",
        (Direction8::East, Lang::Zh) => "东 E",
        (Direction8::East, Lang::En) => "E",
        (Direction8::SouthEast, Lang::Zh) => "东南",
        (Direction8::SouthEast, Lang::En) => "SE",
        (Direction8::South, Lang::Zh) => "南 S",
        (Direction8::South, Lang::En) => "S",
        (Direction8::SouthWest, Lang::Zh) => "西南",
        (Direction8::SouthWest, Lang::En) => "SW",
        (Direction8::West, Lang::Zh) => "西 W",
        (Direction8::West, Lang::En) => "W",
        (Direction8::NorthWest, Lang::Zh) => "西北",
        (Direction8::NorthWest, Lang::En) => "NW",
    }
}

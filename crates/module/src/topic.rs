pub(crate) const TOPIC_COUNT: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    PlayerEntering,
    PlayerEntered,
    PlayerLeft,
    TileChanged,
    TileBroken,
    Login,
    Chat,
    Command,
}

impl Topic {
    pub const ALL: [Self; TOPIC_COUNT] = [
        Self::PlayerEntering,
        Self::PlayerEntered,
        Self::PlayerLeft,
        Self::TileChanged,
        Self::TileBroken,
        Self::Login,
        Self::Chat,
        Self::Command,
    ];

    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Topics(u16);

impl Topics {
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self((1 << TOPIC_COUNT) - 1);

    #[must_use]
    pub const fn with(self, topic: Topic) -> Self {
        Self(self.0 | 1 << topic.index())
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn contains(self, topic: Topic) -> bool {
        self.0 & (1 << topic.index()) != 0
    }
}

impl<const N: usize> From<[Topic; N]> for Topics {
    fn from(topics: [Topic; N]) -> Self {
        topics.into_iter().fold(Self::NONE, Self::with)
    }
}

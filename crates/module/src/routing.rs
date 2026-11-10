use cobalt_protocol::{C2s, Frame};

use crate::error::ClientError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Stop,
}

pub type Handled = Result<Verdict, ClientError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageKind {
    Authenticating,
    Loading,
    Spawning,
    Playing,
}

impl StageKind {
    pub const ALL: [Self; 4] =
        [Self::Authenticating, Self::Loading, Self::Spawning, Self::Playing];

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Authenticating => Self::Loading,
            Self::Loading => Self::Spawning,
            Self::Spawning | Self::Playing => Self::Playing,
        }
    }

    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone)]
pub struct Incoming<'data> {
    pub frame: Frame<'data>,
    pub packet: Option<C2s<'data>>,
}

#[derive(Debug, Clone)]
pub struct Subscription {
    stages: Vec<StageKind>,
    packets: Option<Vec<u8>>,
}

impl Subscription {
    pub fn playing(packets: impl IntoIterator<Item = u8>) -> Self {
        Self::packets_in([StageKind::Playing], packets)
    }

    pub fn packets_in(
        stages: impl IntoIterator<Item = StageKind>,
        packets: impl IntoIterator<Item = u8>,
    ) -> Self {
        Self { stages: stages.into_iter().collect(), packets: Some(packets.into_iter().collect()) }
    }

    pub fn every_packet_in(stages: impl IntoIterator<Item = StageKind>) -> Self {
        Self { stages: stages.into_iter().collect(), packets: None }
    }

    #[must_use]
    pub fn covers(&self, stage: StageKind, kind: u8) -> bool {
        self.stages.contains(&stage)
            && self.packets.as_ref().is_none_or(|packets| packets.contains(&kind))
    }
}

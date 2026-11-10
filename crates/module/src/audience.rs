use crate::client::ClientId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    Everyone,
    Except(ClientId),
    Only(ClientId),
}

impl Audience {
    #[must_use]
    pub const fn includes(self, id: ClientId) -> bool {
        match self {
            Self::Everyone => true,
            Self::Except(excluded) => excluded.get() != id.get(),
            Self::Only(target) => target.get() == id.get(),
        }
    }
}

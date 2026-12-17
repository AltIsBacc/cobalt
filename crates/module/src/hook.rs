use crate::client::ClientId;
use crate::topic::Topic;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sender {
    Console,
    Player(ClientId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginEvent {
    id: ClientId,
    name: String,
    denial: Option<String>,
}

impl LoginEvent {
    #[must_use]
    pub fn new(id: ClientId, name: impl Into<String>) -> Self {
        Self { id, name: name.into(), denial: None }
    }

    #[must_use]
    pub const fn id(&self) -> ClientId {
        self.id
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn deny(&mut self, reason: impl Into<String>) {
        self.denial = Some(reason.into());
    }

    #[must_use]
    pub fn denial(&self) -> Option<&str> {
        self.denial.as_deref()
    }

    #[must_use]
    pub const fn is_denied(&self) -> bool {
        self.denial.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatEvent {
    author: ClientId,
    message: String,
    cancelled: bool,
}

impl ChatEvent {
    #[must_use]
    pub fn new(author: ClientId, message: impl Into<String>) -> Self {
        Self { author, message: message.into(), cancelled: false }
    }

    #[must_use]
    pub const fn author(&self) -> ClientId {
        self.author
    }

    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn set_message(&mut self, message: impl Into<String>) {
        self.message = message.into();
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
    }

    #[must_use]
    pub const fn is_cancelled(&self) -> bool {
        self.cancelled
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEvent {
    sender: Sender,
    line: String,
    handled: bool,
    output: Vec<String>,
}

impl CommandEvent {
    #[must_use]
    pub fn new(sender: Sender, line: impl Into<String>) -> Self {
        Self { sender, line: line.into(), handled: false, output: Vec::new() }
    }

    #[must_use]
    pub const fn sender(&self) -> Sender {
        self.sender
    }

    #[must_use]
    pub fn line(&self) -> &str {
        &self.line
    }

    pub fn handle(&mut self) {
        self.handled = true;
    }

    #[must_use]
    pub const fn is_handled(&self) -> bool {
        self.handled
    }

    pub fn reply(&mut self, text: impl Into<String>) {
        self.output.push(text.into());
    }

    #[must_use]
    pub fn output(&self) -> &[String] {
        &self.output
    }

    pub fn take_output(&mut self) -> Vec<String> {
        std::mem::take(&mut self.output)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Hook {
    Login(LoginEvent),
    Chat(ChatEvent),
    Command(CommandEvent),
}

impl Hook {
    #[must_use]
    pub const fn topic(&self) -> Topic {
        match self {
            Self::Login(_) => Topic::Login,
            Self::Chat(_) => Topic::Chat,
            Self::Command(_) => Topic::Command,
        }
    }
}

impl From<LoginEvent> for Hook {
    fn from(event: LoginEvent) -> Self {
        Self::Login(event)
    }
}

impl From<ChatEvent> for Hook {
    fn from(event: ChatEvent) -> Self {
        Self::Chat(event)
    }
}

impl From<CommandEvent> for Hook {
    fn from(event: CommandEvent) -> Self {
        Self::Command(event)
    }
}

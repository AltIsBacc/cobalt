use cobalt_protocol::module::{CHAT_MODULE, ChatBroadcast, ChatRequest};
use cobalt_protocol::registry::NetModule;
use cobalt_protocol::{C2s, Color, Decode, Encode, NetworkText, Packet, Reader, Remainder, Writer};

use crate::engine::{
    Audience, ChatEvent, ClientError, CommandEvent, Context, Handled, Incoming, Module, Sender,
    Subscription, Topic, Topics, Verdict,
};
use crate::model::ClientId;

const SAY: &str = "Say";
const MAX_CHAT_BYTES: usize = 512;
const WHITE: Color = Color { r: 255, g: 255, b: 255 };
const SERVER_AUTHOR: u8 = u8::MAX;

pub(super) struct ChatModule;

impl Module for ChatModule {
    fn name(&self) -> &'static str {
        "chat"
    }

    fn topics(&self) -> Topics {
        Topics::from([Topic::Chat, Topic::Command])
    }

    fn subscriptions(&self) -> Vec<Subscription> {
        vec![Subscription::playing([NetModule::ID])]
    }

    fn packet(&mut self, cx: &mut Context<'_>, from: ClientId, incoming: &Incoming<'_>) -> Handled {
        let Some(C2s::NetModule(module)) = &incoming.packet else { return Ok(Verdict::Pass) };
        if module.module != CHAT_MODULE {
            return Ok(Verdict::Pass);
        }
        let request = ChatRequest::decode(&mut Reader::new(module.rest.0))?;
        submit(cx, from, &request);
        Ok(Verdict::Stop)
    }

    fn chat(&mut self, cx: &mut Context<'_>, event: &mut ChatEvent) -> Result<(), ClientError> {
        let author = event.author();
        if cx.player(author).is_none() {
            return Ok(());
        }
        say(cx, Audience::Everyone, author.get(), event.message())
    }

    fn command(
        &mut self,
        cx: &mut Context<'_>,
        event: &mut CommandEvent,
    ) -> Result<(), ClientError> {
        if !event.is_handled() {
            let message = format!("unknown command: {}", event.line());
            event.reply(message);
        }
        if let Sender::Player(id) = event.sender() {
            for line in event.take_output() {
                say(cx, Audience::Only(id), SERVER_AUTHOR, &line)?;
            }
        }

        
        Ok(())
    }
}

fn submit(cx: &mut Context<'_>, id: ClientId, request: &ChatRequest<'_>) {
    let text = request.text.trim();
    if request.command != SAY || text.is_empty() || text.len() > MAX_CHAT_BYTES {
        return;
    }
    match text.strip_prefix('/') {
        Some("") => {}
        Some(line) => cx.fire(CommandEvent::new(Sender::Player(id), line)),
        None => cx.fire(ChatEvent::new(id, text)),
    }
}

fn say(
    cx: &mut Context<'_>,
    audience: Audience,
    author: u8,
    text: &str,
) -> Result<(), ClientError> {
    let mut body = Vec::new();
    ChatBroadcast { author, text: NetworkText::Literal(text), color: WHITE }
        .encode(&mut Writer::new(&mut body))?;
    let module = NetModule { module: CHAT_MODULE, rest: Remainder(&body) };
    cx.broadcast(audience, module.into());
    Ok(())
}

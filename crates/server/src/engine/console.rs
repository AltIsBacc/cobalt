use std::time::Instant;

use cobalt_module::brigadier::{BuildExecute, Then, integer_u32, literal};
use cobalt_module::{
    ClientError, CommandEvent, Commands, Context, Module, Sender, Topic, Topics, action,
};

use crate::config::ServerConfig;

pub(super) struct ConsoleModule {
    commands: Commands,
}

impl ConsoleModule {
    pub(super) fn new(config: &ServerConfig) -> Self {
        let started = Instant::now();
        let max_players = usize::from(config.max_players);

        let status = literal::<Sender>("status").build_exec(move |_: Sender| {
            action(move |cx, event| {
                event.reply(format!(
                    "{}: {}/{} players, {} tps, {} ticks, up {:.0?}",
                    cx.world().header.name,
                    cx.players().count(),
                    max_players,
                    cx.tick_rate(),
                    cx.tick(),
                    started.elapsed(),
                ));
                Ok(())
            })
        });

        let tick = literal::<Sender>("tick").then(integer_u32("rate").build_exec(
            |_: Sender, rate: u32| {
                action(move |cx, event| {
                    match cx.set_tick_rate(rate) {
                        Ok(()) => event.reply(format!("tick rate set to {rate}")),
                        Err(error) => event.reply(error),
                    }
                    Ok(())
                })
            },
        ));

        Self { commands: Commands::new().with(status).with(tick) }
    }
}

impl Module for ConsoleModule {
    fn name(&self) -> &'static str {
        "console"
    }

    fn topics(&self) -> Topics {
        Topics::from([Topic::Command])
    }

    fn command(
        &mut self,
        cx: &mut Context<'_>,
        event: &mut CommandEvent,
    ) -> Result<(), ClientError> {
        if event.sender() == Sender::Console {
            self.commands.run(cx, event)
        } else {
            Ok(())
        }
    }
}

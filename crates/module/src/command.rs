use std::convert::Infallible;

use brigadier_rs::Execute;

use crate::context::Context;
use crate::error::ClientError;
use crate::hook::{CommandEvent, Sender};

const ERROR_CONTEXT: usize = 16;

type Run = Box<dyn FnOnce(&mut Context<'_>, &mut CommandEvent) -> Result<(), ClientError> + Send>;

pub struct Action(Run);

impl Action {
    pub fn new(
        run: impl FnOnce(&mut Context<'_>, &mut CommandEvent) -> Result<(), ClientError>
        + Send
        + 'static,
    ) -> Self {
        Self(Box::new(run))
    }

    fn run(self, cx: &mut Context<'_>, event: &mut CommandEvent) -> Result<(), ClientError> {
        (self.0)(cx, event)
    }
}

pub fn action(
    run: impl FnOnce(&mut Context<'_>, &mut CommandEvent) -> Result<(), ClientError>
    + Send
    + 'static,
) -> Result<Action, Infallible> {
    Ok(Action::new(run))
}

enum Attempted {
    Run(Action),
    Failed(String),
    Skip,
}

trait Attempt: Send {
    fn attempt(&self, sender: Sender, line: &str) -> Attempted;
}

impl<T> Attempt for T
where
    T: Execute<Sender, Action> + Send,
{
    fn attempt(&self, sender: Sender, line: &str) -> Attempted {
        match self.execute(sender, line) {
            Ok(("", action)) => Attempted::Run(action),
            Ok(_) | Err(nom::Err::Error(_) | nom::Err::Incomplete(_)) => Attempted::Skip,
            Err(nom::Err::Failure(error)) => Attempted::Failed(error.convert(line, ERROR_CONTEXT)),
        }
    }
}

#[derive(Default)]
pub struct Commands {
    parsers: Vec<Box<dyn Attempt>>,
}

impl Commands {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with(mut self, parser: impl Execute<Sender, Action> + Send + 'static) -> Self {
        self.parsers.push(Box::new(parser));
        self
    }

    pub fn run(&self, cx: &mut Context<'_>, event: &mut CommandEvent) -> Result<(), ClientError> {
        if event.is_handled() {
            return Ok(());
        }
        for parser in &self.parsers {
            match parser.attempt(event.sender(), event.line()) {
                Attempted::Run(action) => {
                    event.handle();
                    return action.run(cx, event);
                }
                Attempted::Failed(message) => {
                    event.handle();
                    event.reply(message);
                    return Ok(());
                }
                Attempted::Skip => {}
            }
        }
        Ok(())
    }
}

use anyhow::Result;
use cobalt_server::RunningServer;
use derive_more::derive::{Constructor, Deref, DerefMut};
use inquire::InquireError;

const PROMPT: &str = ">>";

#[derive(Constructor, Deref, DerefMut)]
pub struct ServerConsole(RunningServer);

impl ServerConsole {
    pub async fn start(self) -> Result<()> {
        if let Some(addr) = self.local_addr() {
            println!("Listening on {addr}");
        }

        let handle = self.handle().clone();
        loop {
            let prompt = tokio::task::spawn_blocking(|| inquire::Text::new(PROMPT).prompt());
            let line = match prompt.await? {
                Ok(line) => line,
                Err(InquireError::OperationCanceled | InquireError::OperationInterrupted) => break,
                Err(error) => return Err(error.into()),
            };
            let line = line.trim();
            if matches!(line, "exit" | "exit-nosave" | "q") {
                break;
            }
            for output in handle.command(line).await? {
                println!("{output}");
            }
        }

        handle.shutdown().await?;
        Ok(())
    }
}

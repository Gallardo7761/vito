use serenity::{
    all::{CommandInteraction, Context, CreateCommand, CreateInteractionResponseMessage},
    async_trait,
};

use super::{Playback, autoleave, listener_guild};
use crate::{
    commands::{CommandResult, VCommand, reply},
    embeds,
};

pub struct Skip;

#[async_trait]
impl VCommand for Skip {
    fn name(&self) -> &str {
        "skip"
    }

    fn register(&self) -> CreateCommand {
        CreateCommand::new(self.name()).description("Salta la canción que está sonando")
    }

    async fn run(&self, ctx: &Context, cmd: &CommandInteraction) -> CommandResult {
        let Some(guild_id) = listener_guild(ctx, cmd).await? else {
            return Ok(());
        };
        let playback = Playback::new(ctx, guild_id).await?;

        // The queue moves here, not in the end event: with the track on loop
        // that event would play the same track again.
        let skipped = {
            let mut players = playback.players.lock().await;
            players.get_mut(&guild_id).and_then(|player| {
                let title = player.queue.current()?.title().to_string();
                let next = player.queue.skip().cloned();
                Some((title, next, player.detach()))
            })
        };
        let Some((title, next, old)) = skipped else {
            return reply::send(ctx, cmd, reply::error_message("No está sonando nada")).await;
        };

        if let Some(old) = old {
            let _ = old.stop();
        }

        let mut text = format!("⏭️ Saltada: **{title}**");
        match next {
            Some(next) => {
                text.push_str(&format!("\n▶️ Ahora: **{}**", next.title()));
                playback.play(&next).await?;
            }
            None => {
                text.push_str("\nLa cola se ha acabado");
                autoleave::leave_when_idle(playback);
            }
        }

        let embed = embeds::base().description(text);
        reply::send(
            ctx,
            cmd,
            CreateInteractionResponseMessage::new().embed(embed),
        )
        .await
    }
}

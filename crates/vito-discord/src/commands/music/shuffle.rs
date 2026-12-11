use serenity::{
    all::{CommandInteraction, Context, CreateCommand, CreateInteractionResponseMessage},
    async_trait,
};

use super::{listener_guild, players};
use crate::{
    commands::{CommandResult, VCommand, reply},
    embeds,
};

pub struct Shuffle;

#[async_trait]
impl VCommand for Shuffle {
    fn name(&self) -> &str {
        "shuffle"
    }

    fn register(&self) -> CreateCommand {
        CreateCommand::new(self.name()).description("Baraja las canciones que están en la cola")
    }

    async fn run(&self, ctx: &Context, cmd: &CommandInteraction) -> CommandResult {
        let Some(guild_id) = listener_guild(ctx, cmd).await? else {
            return Ok(());
        };

        let shuffled = {
            let players = players(ctx).await?;
            let mut players = players.lock().await;
            players.get_mut(&guild_id).and_then(|player| {
                let count = player.queue.upcoming_len();
                (count >= 2).then(|| {
                    player.queue.shuffle(&mut rand::rng());
                    count
                })
            })
        };
        let Some(count) = shuffled else {
            return reply::send(
                ctx,
                cmd,
                reply::error_message("Hacen falta al menos 2 canciones en la cola"),
            )
            .await;
        };

        let embed = embeds::base().description(format!("🔀 {count} canciones barajadas"));
        reply::send(
            ctx,
            cmd,
            CreateInteractionResponseMessage::new().embed(embed),
        )
        .await
    }
}

use serenity::{
    all::{
        CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
        CreateInteractionResponseMessage,
    },
    async_trait,
};
use vito_core::music::track::{format_duration, parse_duration};

use super::{Playback, listener_guild};
use crate::{
    commands::{CommandResult, VCommand, options, reply},
    embeds,
};

pub struct Seek;

#[async_trait]
impl VCommand for Seek {
    fn name(&self) -> &str {
        "seek"
    }

    fn register(&self) -> CreateCommand {
        CreateCommand::new(self.name())
            .description("Salta a un momento de la canción")
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "momento",
                    "Por ejemplo 90, 1:30 o 1:02:45",
                )
                .required(true),
            )
    }

    async fn run(&self, ctx: &Context, cmd: &CommandInteraction) -> CommandResult {
        let input = {
            let options = cmd.data.options();
            options::get_string(&options, "momento").unwrap_or_default()
        };
        let Some(position) = parse_duration(&input) else {
            return reply::send(
                ctx,
                cmd,
                reply::error_message("No entiendo ese momento: usa 90, 1:30 o 1:02:45"),
            )
            .await;
        };
        let Some(guild_id) = listener_guild(ctx, cmd).await? else {
            return Ok(());
        };
        let playback = Playback::new(ctx, guild_id).await?;

        let current = {
            let players = playback.players.lock().await;
            players
                .get(&guild_id)
                .and_then(|player| player.queue.current().cloned())
        };
        let Some(track) = current else {
            return reply::send(ctx, cmd, reply::error_message("No está sonando nada")).await;
        };
        let Some(duration) = track.duration() else {
            return reply::send(
                ctx,
                cmd,
                reply::error_message("No puedo moverme en un directo"),
            )
            .await;
        };
        if position >= duration {
            let text = format!("La canción dura {}", format_duration(duration));
            return reply::send(ctx, cmd, reply::error_message(&text)).await;
        }

        // Restarts the same track from there: the old one's end event is
        // ignored because play_at changes the generation.
        playback.play_at(&track, position).await?;

        let embed = embeds::base().description(format!(
            "⏩ **{}** desde el {}",
            track.title(),
            format_duration(position)
        ));
        reply::send(
            ctx,
            cmd,
            CreateInteractionResponseMessage::new().embed(embed),
        )
        .await
    }
}

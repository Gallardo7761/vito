use serenity::{
    all::{
        CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
        CreateInteractionResponseMessage,
    },
    async_trait,
};
use vito_core::music::queue::LoopMode;

use super::{listener_guild, loop_label, players};
use crate::{
    commands::{CommandResult, VCommand, options, reply},
    embeds,
};

pub struct Loop;

#[async_trait]
impl VCommand for Loop {
    fn name(&self) -> &str {
        "loop"
    }

    fn register(&self) -> CreateCommand {
        let mode = LoopMode::ALL.into_iter().fold(
            CreateCommandOption::new(CommandOptionType::String, "modo", "Qué repetir")
                .required(true),
            |option, mode| option.add_string_choice(loop_label(mode), mode.as_str()),
        );
        CreateCommand::new(self.name())
            .description("Repite la canción o la cola, o quita el bucle")
            .add_option(mode)
    }

    async fn run(&self, ctx: &Context, cmd: &CommandInteraction) -> CommandResult {
        let mode = {
            let options = cmd.data.options();
            options::get_string(&options, "modo")
        };
        let Some(mode) = mode.and_then(|mode| mode.parse::<LoopMode>().ok()) else {
            return reply::send(ctx, cmd, reply::error_message("Modo de bucle desconocido")).await;
        };
        let Some(guild_id) = listener_guild(ctx, cmd).await? else {
            return Ok(());
        };

        players(ctx)
            .await?
            .lock()
            .await
            .entry(guild_id)
            .or_default()
            .queue
            .set_loop(mode);

        let embed = embeds::base().description(loop_label(mode));
        reply::send(
            ctx,
            cmd,
            CreateInteractionResponseMessage::new().embed(embed),
        )
        .await
    }
}

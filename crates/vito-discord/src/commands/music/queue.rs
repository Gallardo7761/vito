use std::time::Duration;

use serenity::{
    all::{
        ButtonStyle, CommandInteraction, Context, CreateActionRow, CreateButton, CreateCommand,
        CreateEmbed, CreateInteractionResponse, CreateInteractionResponseMessage,
        EditInteractionResponse, GuildId,
    },
    async_trait,
};
use vito_core::music::queue::LoopMode;

use super::{Players, guild_id, loop_label, players, track_embed};
use crate::commands::{CommandResult, VCommand, reply};

const PAGE_SIZE: usize = 10;
const MAX_TITLE: usize = 80;
const BUTTONS_TIMEOUT: Duration = Duration::from_secs(120);

const PREVIOUS: &str = "queue_previous";
const NEXT: &str = "queue_next";

pub struct Queue;

#[async_trait]
impl VCommand for Queue {
    fn name(&self) -> &str {
        "queue"
    }

    fn register(&self) -> CreateCommand {
        CreateCommand::new(self.name()).description("Muestra lo que está sonando y lo que viene")
    }

    async fn run(&self, ctx: &Context, cmd: &CommandInteraction) -> CommandResult {
        let guild_id = guild_id(cmd)?;
        let players = players(ctx).await?;

        let Some((embed, mut page, pages)) = render(&players, guild_id, 0).await else {
            return reply::send(ctx, cmd, reply::error_message("La cola está vacía")).await;
        };
        reply::send(
            ctx,
            cmd,
            CreateInteractionResponseMessage::new()
                .embed(embed)
                .components(buttons(page, pages)),
        )
        .await?;
        if pages < 2 {
            return Ok(());
        }

        // Each press redraws the page with the queue as it is now: it may
        // have changed since the message was sent.
        let message = cmd.get_response(&ctx.http).await?;
        while let Some(press) = message
            .await_component_interaction(&ctx.shard)
            .timeout(BUTTONS_TIMEOUT)
            .await
        {
            let wanted = match press.data.custom_id.as_str() {
                PREVIOUS => page.saturating_sub(1),
                NEXT => page + 1,
                _ => page,
            };
            let update = match render(&players, guild_id, wanted).await {
                Some((embed, new_page, new_pages)) => {
                    page = new_page;
                    CreateInteractionResponseMessage::new()
                        .embed(embed)
                        .components(buttons(new_page, new_pages))
                }
                None => CreateInteractionResponseMessage::new()
                    .embed(crate::embeds::base().description("La cola está vacía"))
                    .components(vec![]),
            };
            press
                .create_response(&ctx.http, CreateInteractionResponse::UpdateMessage(update))
                .await?;
        }

        cmd.edit_response(&ctx.http, EditInteractionResponse::new().components(vec![]))
            .await?;
        Ok(())
    }
}

async fn render(
    players: &Players,
    guild_id: GuildId,
    page: usize,
) -> Option<(CreateEmbed, usize, usize)> {
    let players = players.lock().await;
    let queue = &players.get(&guild_id)?.queue;
    let current = queue.current()?;
    let shown = queue.upcoming_page(page, PAGE_SIZE);

    let mut embed = track_embed(current).title("🎶 Sonando");
    if !shown.tracks.is_empty() {
        let lines: Vec<String> = shown
            .tracks
            .iter()
            .map(|(position, track)| {
                let title: String = track.title().chars().take(MAX_TITLE).collect();
                format!("{position}. {title}")
            })
            .collect();
        let mut name = format!("Siguientes ({})", queue.upcoming_len());
        if shown.pages > 1 {
            name.push_str(&format!(" · página {}/{}", shown.page + 1, shown.pages));
        }
        embed = embed.field(name, lines.join("\n"), false);
    }
    if queue.loop_mode() != LoopMode::Off {
        embed = embed.field("Bucle", loop_label(queue.loop_mode()), false);
    }
    Some((embed, shown.page, shown.pages))
}

fn buttons(page: usize, pages: usize) -> Vec<CreateActionRow> {
    if pages < 2 {
        return vec![];
    }
    vec![CreateActionRow::Buttons(vec![
        CreateButton::new(PREVIOUS)
            .label("◀ Anterior")
            .style(ButtonStyle::Secondary)
            .disabled(page == 0),
        CreateButton::new(NEXT)
            .label("Siguiente ▶")
            .style(ButtonStyle::Secondary)
            .disabled(page + 1 >= pages),
    ])]
}

use rand::seq::SliceRandom;
use serenity::{
    all::{
        CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
        CreateEmbed, EditInteractionResponse,
    },
    async_trait,
};
use vito_core::logging::{VLogger, VLoggerContext};
use vito_core::music::track::Track;

use super::source::{self, Loaded, Origin};
use super::{Playback, autoleave, bot_channel, guild_id, spotify, track_embed, user_channel};
use crate::{
    commands::{CommandResult, VCommand, options, reply},
    embeds,
};

pub struct Play;

#[async_trait]
impl VCommand for Play {
    fn name(&self) -> &str {
        "play"
    }

    fn register(&self) -> CreateCommand {
        let origin = Origin::CHOICES.into_iter().fold(
            CreateCommandOption::new(
                CommandOptionType::String,
                "origen",
                "Dónde buscar si no es un enlace (YouTube por defecto)",
            ),
            |option, (name, value)| option.add_string_choice(name, value),
        );

        CreateCommand::new(self.name())
            .description("Pone canciones o playlists de YouTube o Spotify")
            .add_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "query",
                    "Enlace de YouTube o Spotify, o lo que quieras buscar",
                )
                .required(true),
            )
            .add_option(origin)
            .add_option(CreateCommandOption::new(
                CommandOptionType::Boolean,
                "next",
                "Ponerla la siguiente en vez de al final de la cola",
            ))
            .add_option(CreateCommandOption::new(
                CommandOptionType::Boolean,
                "shuffle",
                "Barajar la playlist o el álbum antes de añadirlo",
            ))
    }

    async fn run(&self, ctx: &Context, cmd: &CommandInteraction) -> CommandResult {
        let (input, origin, next, shuffle) = {
            let options = cmd.data.options();
            (
                options::get_string(&options, "query").unwrap_or_default(),
                Origin::parse(options::get_string(&options, "origen").as_deref()),
                options::get_bool(&options, "next").unwrap_or(false),
                options::get_bool(&options, "shuffle").unwrap_or(false),
            )
        };

        let guild_id = guild_id(cmd)?;
        let Some(channel_id) = user_channel(ctx, guild_id, cmd.user.id) else {
            return reply::send(
                ctx,
                cmd,
                reply::error_message("Métete en un canal de voz primero"),
            )
            .await;
        };

        let playback = Playback::new(ctx, guild_id).await?;
        let bot = bot_channel(&playback.manager, guild_id).await;
        let busy = {
            let mut players = playback.players.lock().await;
            if bot.is_none() {
                players.remove(&guild_id);
            }
            players
                .get(&guild_id)
                .is_some_and(|player| !player.queue.is_empty())
        };
        if busy && bot.is_some_and(|bot| bot != channel_id.into()) {
            return reply::send(
                ctx,
                cmd,
                reply::error_message("Estoy poniendo música en otro canal"),
            )
            .await;
        }

        cmd.defer(&ctx.http).await?;

        if bot != Some(channel_id.into())
            && let Err(e) = playback.manager.join(guild_id, channel_id).await
        {
            edit_error(ctx, cmd, "No he podido entrar en tu canal de voz").await?;
            return Err(e.into());
        }

        let spotify = spotify::get(ctx).await?;
        let loaded = source::load(
            &playback.http,
            &spotify,
            &input,
            origin,
            cmd.user.display_name(),
        )
        .await;
        let mut loaded = match loaded {
            Ok(loaded) => loaded,
            Err(e) => {
                autoleave::leave_when_idle(playback.clone());
                edit_error(ctx, cmd, e.message).await?;
                return e.cause.map_or(Ok(()), Err);
            }
        };
        if shuffle {
            loaded.tracks.shuffle(&mut rand::rng());
        }

        let Some(first) = loaded.tracks.first().cloned() else {
            return edit_error(ctx, cmd, "No he encontrado nada con eso").await;
        };
        VLogger::new(VLoggerContext::Discord).info(&format!(
            "\"{input}\" resolved to {} track(s), first \"{}\" <{}>",
            loaded.tracks.len(),
            first.title(),
            first.url()
        ));

        let position = {
            let mut players = playback.players.lock().await;
            let player = players.entry(guild_id).or_default();
            player.text_channel = Some(cmd.channel_id);
            let queue = &mut player.queue;
            let tracks = loaded.tracks.iter().cloned();
            if next {
                queue.insert_many(tracks)
            } else {
                queue.push_many(tracks)
            }
        }
        .unwrap_or_default();

        if position == 0 {
            playback.play(&first).await?;
        }

        let embed = added_embed(&loaded, &first, position);
        cmd.edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
            .await?;
        Ok(())
    }
}

fn added_embed(loaded: &Loaded, first: &Track, position: usize) -> CreateEmbed {
    let Some((name, url)) = &loaded.collection else {
        let title = if position == 0 {
            "▶️ Sonando".to_string()
        } else {
            format!("➕ En la cola (posición {position})")
        };
        return track_embed(first).title(title);
    };

    let count = loaded.tracks.len();
    let songs = if count == 1 { "canción" } else { "canciones" };
    let mut text = format!("De **[{name}]({url})**");
    if loaded.left_out > 0 {
        text.push_str(&format!(
            "\n-# Solo las primeras {}: el resto no cabe",
            source::MAX_TRACKS
        ));
    }

    if position == 0 {
        text.push_str("\n▶️ Empieza a sonar la primera");
    } else {
        text.push_str(&format!("\nLa primera va en la posición {position}"));
    }

    track_embed(first)
        .title(format!("➕ {count} {songs} añadidas"))
        .field("Lista", text, false)
}

async fn edit_error(ctx: &Context, cmd: &CommandInteraction, text: &str) -> CommandResult {
    let embed = embeds::base().description(format!("❌ {text}"));
    cmd.edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
        .await?;
    Ok(())
}

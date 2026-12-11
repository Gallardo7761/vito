pub mod autoleave;
pub mod leave;
pub mod pause;
pub mod play;
pub mod queue;
pub mod resume;
pub mod seek;
pub mod shuffle;
pub mod skip;
pub mod source;
pub mod spotify;
pub mod stop;
pub mod track_loop;

use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use vito_core::logging::{VLogger, VLoggerContext};
use vito_core::music::queue::{LoopMode, Queue};
use vito_core::music::track::{Track, format_duration};
use serenity::all::{
    ChannelId, CommandInteraction, Context, CreateEmbed, CreateInteractionResponseMessage,
    CreateMessage, GuildId, Http, MessageId, UserId,
};
use serenity::async_trait;
use serenity::prelude::TypeMapKey;
use songbird::input::ChildContainer;
use songbird::tracks::{PlayMode, TrackHandle, TrackResult};
use songbird::{Event, EventContext, Songbird, TrackEvent};
use tokio::sync::Mutex;

use crate::commands::{CommandResult, reply};
use crate::embeds;

pub struct HttpKey;

impl TypeMapKey for HttpKey {
    type Value = reqwest::Client;
}

#[derive(Default)]
pub struct Player {
    pub queue: Queue,
    pub handle: Option<TrackHandle>,
    // Goes up every time a track starts or the music is stopped on purpose.
    // Each track's end event remembers the generation it was started with
    // and does nothing if it changed: stopping a track ourselves (skip, seek,
    // stop) fires that event too, and it must not move the queue again.
    generation: u64,
    // Where /play was last used: tracks that start on their own are
    // announced there.
    pub text_channel: Option<ChannelId>,
    // The last announcement, deleted when the next one is sent so the
    // channel does not fill up.
    announcement: Option<(ChannelId, MessageId)>,
}

impl Player {
    // Makes the end event of the current track do nothing and returns its
    // handle, for the caller to stop once the lock is released.
    pub fn detach(&mut self) -> Option<TrackHandle> {
        self.generation += 1;
        self.handle.take()
    }
}

pub type Players = Arc<Mutex<HashMap<GuildId, Player>>>;

pub struct PlayersKey;

impl TypeMapKey for PlayersKey {
    type Value = Players;
}

pub fn guild_id(cmd: &CommandInteraction) -> CommandResult<GuildId> {
    cmd.guild_id
        .ok_or_else(|| "music command used outside a server".into())
}

pub async fn http(ctx: &Context) -> CommandResult<reqwest::Client> {
    ctx.data
        .read()
        .await
        .get::<HttpKey>()
        .cloned()
        .ok_or_else(|| "HTTP client not in the TypeMap".into())
}

pub async fn players(ctx: &Context) -> CommandResult<Players> {
    ctx.data
        .read()
        .await
        .get::<PlayersKey>()
        .cloned()
        .ok_or_else(|| "players not in the TypeMap".into())
}

pub async fn manager(ctx: &Context) -> CommandResult<Arc<Songbird>> {
    songbird::get(ctx)
        .await
        .ok_or_else(|| "songbird not registered".into())
}

pub fn user_channel(ctx: &Context, guild_id: GuildId, user_id: UserId) -> Option<ChannelId> {
    let guild = ctx.cache.guild(guild_id)?;
    guild.voice_states.get(&user_id)?.channel_id
}

pub async fn bot_channel(manager: &Songbird, guild_id: GuildId) -> Option<songbird::id::ChannelId> {
    let call = manager.get(guild_id)?;
    call.lock().await.current_channel()
}

pub async fn listener_guild(
    ctx: &Context,
    cmd: &CommandInteraction,
) -> CommandResult<Option<GuildId>> {
    let guild_id = guild_id(cmd)?;
    let manager = manager(ctx).await?;

    let Some(bot) = bot_channel(&manager, guild_id).await else {
        reply::send(
            ctx,
            cmd,
            reply::error_message("No estoy en ningún canal de voz"),
        )
        .await?;
        return Ok(None);
    };

    let user = user_channel(ctx, guild_id, cmd.user.id).map(songbird::id::ChannelId::from);
    if user != Some(bot) {
        reply::send(
            ctx,
            cmd,
            reply::error_message("Tienes que estar en mi canal de voz"),
        )
        .await?;
        return Ok(None);
    }

    Ok(Some(guild_id))
}

pub async fn control(
    ctx: &Context,
    cmd: &CommandInteraction,
    action: fn(&TrackHandle) -> TrackResult<()>,
    done: &str,
) -> CommandResult {
    let Some(guild_id) = listener_guild(ctx, cmd).await? else {
        return Ok(());
    };

    let playing = {
        let players = players(ctx).await?;
        let players = players.lock().await;
        players.get(&guild_id).and_then(|player| {
            let title = player.queue.current()?.title().to_string();
            Some((player.handle.clone()?, title))
        })
    };
    let Some((handle, title)) = playing else {
        return reply::send(ctx, cmd, reply::error_message("No está sonando nada")).await;
    };

    action(&handle)?;
    let embed = embeds::base().description(format!("{done}: **{title}**"));
    reply::send(
        ctx,
        cmd,
        CreateInteractionResponseMessage::new().embed(embed),
    )
    .await
}

#[derive(Clone)]
pub struct Playback {
    pub manager: Arc<Songbird>,
    pub http: reqwest::Client,
    pub discord: Arc<Http>,
    pub players: Players,
    pub guild_id: GuildId,
}

impl Playback {
    pub async fn new(ctx: &Context, guild_id: GuildId) -> CommandResult<Self> {
        Ok(Self {
            manager: manager(ctx).await?,
            http: http(ctx).await?,
            discord: ctx.http.clone(),
            players: players(ctx).await?,
            guild_id,
        })
    }

    pub async fn announce(&self, embed: CreateEmbed) {
        let target = {
            let mut players = self.players.lock().await;
            players
                .get_mut(&self.guild_id)
                .and_then(|player| Some((player.text_channel?, player.announcement.take())))
        };
        let Some((channel, old)) = target else {
            return;
        };
        if let Some((old_channel, old)) = old {
            let _ = old_channel.delete_message(&self.discord, old).await;
        }

        let logger = VLogger::new(VLoggerContext::Discord);
        match channel
            .send_message(&self.discord, CreateMessage::new().embed(embed))
            .await
        {
            Ok(message) => {
                if let Some(player) = self.players.lock().await.get_mut(&self.guild_id) {
                    player.announcement = Some((channel, message.id));
                }
            }
            Err(e) => logger.error("Error announcing a track", &e),
        }
    }

    pub async fn leave(&self, reason: &str) {
        let player = self.players.lock().await.remove(&self.guild_id);
        let Some(mut player) = player else {
            let _ = self.manager.remove(self.guild_id).await;
            return;
        };
        if let Some(handle) = player.detach() {
            let _ = handle.stop();
        }
        if let Err(e) = self.manager.remove(self.guild_id).await {
            VLogger::new(VLoggerContext::Discord).error("Error leaving the voice channel", &e);
        }

        if let Some((channel, old)) = player.announcement {
            let _ = channel.delete_message(&self.discord, old).await;
        }
        if let Some(channel) = player.text_channel {
            let embed = embeds::base().description(reason);
            let _ = channel
                .send_message(&self.discord, CreateMessage::new().embed(embed))
                .await;
        }
    }

    pub async fn play(&self, track: &Track) -> CommandResult {
        self.play_at(track, Duration::ZERO).await
    }

    pub async fn play_at(&self, track: &Track, start: Duration) -> CommandResult {
        let call = self
            .manager
            .get(self.guild_id)
            .ok_or("not in a voice channel")?;

        let (generation, old) = {
            let mut players = self.players.lock().await;
            let player = players.entry(self.guild_id).or_default();
            let old = player.detach();
            (player.generation, old)
        };
        if let Some(old) = old {
            let _ = old.stop();
        }

        VLogger::new(VLoggerContext::Discord).info(&format!(
            "Playing \"{}\" <{}> from {}",
            track.title(),
            track.audio(),
            format_duration(start)
        ));
        let source = stream(track.audio(), start)?;
        let handle = call.lock().await.play_input(source.into());
        handle.add_event(
            Event::Track(TrackEvent::End),
            TrackEnd {
                playback: self.clone(),
                generation,
            },
        )?;
        handle.add_event(
            Event::Track(TrackEvent::Error),
            TrackError(track.title().to_string()),
        )?;

        let current = {
            let mut players = self.players.lock().await;
            let player = players.entry(self.guild_id).or_default();
            let current = player.generation == generation;
            if current {
                player.handle = Some(handle.clone());
            }
            current
        };
        if !current {
            let _ = handle.stop();
        }
        Ok(())
    }
}

// Lets yt-dlp download the audio and pipe it to songbird: YouTube answers 403
// to the single whole-file request songbird's own HTTP source would make.
//
// A pipe cannot be rewound, so to start later in the track ffmpeg reads the
// pipe, drops everything before `start` and copies the rest to songbird.
fn stream(source: &str, start: Duration) -> std::io::Result<ChildContainer> {
    let mut ytdlp = Command::new("yt-dlp")
        .args([
            "-q",
            "--no-playlist",
            "--no-cache-dir",
            "-f",
            "ba[abr>0][vcodec=none]/best",
            "-o",
            "-",
            "--",
            source,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    if start.is_zero() {
        return Ok(ytdlp.into());
    }

    let Some(audio) = ytdlp.stdout.take() else {
        return Ok(ytdlp.into());
    };
    let ffmpeg = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-ss"])
        .arg(start.as_secs().to_string())
        .args(["-i", "pipe:0", "-vn", "-c:a", "copy", "-f", "matroska", "pipe:1"])
        .stdin(audio)
        .stdout(Stdio::piped())
        .spawn();
    match ffmpeg {
        Ok(ffmpeg) => Ok(vec![ytdlp, ffmpeg].into()),
        Err(e) => {
            let _ = ytdlp.kill();
            let _ = ytdlp.wait();
            Err(e)
        }
    }
}

struct TrackEnd {
    playback: Playback,
    generation: u64,
}

#[async_trait]
impl songbird::EventHandler for TrackEnd {
    async fn act(&self, ctx: &EventContext<'_>) -> Option<Event> {
        // songbird fires End after Error too: a track that failed is dropped
        // instead of looped, or it would fail forever.
        let failed = matches!(ctx, EventContext::Track(tracks)
            if tracks.iter().any(|(state, _)| matches!(state.playing, PlayMode::Errored(_))));

        let (ended, next, repeat) = {
            let mut players = self.playback.players.lock().await;
            let player = players.get_mut(&self.playback.guild_id)?;
            if player.generation != self.generation {
                return None;
            }
            player.handle = None;
            let ended = player.queue.current().map(|t| t.title().to_string());
            let repeat = !failed && player.queue.loop_mode() == LoopMode::Track;
            let next = if failed {
                player.queue.discard()
            } else {
                player.queue.advance()
            };
            (ended, next.cloned(), repeat)
        };

        let failed_note = ended
            .filter(|_| failed)
            .map(|title| format!("❌ No he podido poner **{title}**"));

        let Some(track) = next else {
            let mut text = failed_note.map(|note| note + "\n").unwrap_or_default();
            text.push_str("✅ Se acabó la cola");
            self.playback.announce(embeds::base().description(text)).await;
            autoleave::leave_when_idle(self.playback.clone());
            return None;
        };

        if let Err(e) = self.playback.play(&track).await {
            VLogger::new(VLoggerContext::Discord).error("Error playing next track", e.as_ref());
            return None;
        }
        // A track on loop is announced once, not on every lap.
        if !repeat {
            let mut embed = track_embed(&track).title("▶️ Sonando");
            if let Some(note) = failed_note {
                embed = embed.field("Saltada", note, false);
            }
            self.playback.announce(embed).await;
        }
        None
    }
}

struct TrackError(String);

#[async_trait]
impl songbird::EventHandler for TrackError {
    async fn act(&self, ctx: &EventContext<'_>) -> Option<Event> {
        if let EventContext::Track(tracks) = ctx {
            for (state, _) in *tracks {
                if let PlayMode::Errored(e) = &state.playing {
                    VLogger::new(VLoggerContext::Discord)
                        .error(&format!("Error playing \"{}\"", self.0), e);
                }
            }
        }
        None
    }
}

pub fn loop_label(mode: LoopMode) -> &'static str {
    match mode {
        LoopMode::Off => "➡️ Sin bucle",
        LoopMode::Track => "🔂 Repetir la canción",
        LoopMode::Queue => "🔁 Repetir la cola",
    }
}

pub fn track_embed(track: &Track) -> CreateEmbed {
    let duration = track
        .duration()
        .map_or("🔴 En directo".to_string(), format_duration);

    let embed = embeds::base()
        .description(format!("**[{}]({})**", track.title(), track.url()))
        .field("Autor", track.author(), true)
        .field("Duración", duration, true)
        .field("Pedida por", track.requested_by(), true);

    match track.thumbnail() {
        Some(thumbnail) => embed.thumbnail(thumbnail),
        None => embed,
    }
}

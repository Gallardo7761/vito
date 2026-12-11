// Leaves the voice channel when nobody is listening or nothing is queued.

use std::time::Duration;

use serenity::all::{Context, GuildId, VoiceState};
use vito_core::logging::{VLogger, VLoggerContext};

use super::{Playback, bot_channel, manager, players};

const IDLE_TIMEOUT: Duration = Duration::from_mins(5);
const ALONE_TIMEOUT: Duration = Duration::from_secs(30);

pub fn leave_when_idle(playback: Playback) {
    tokio::spawn(async move {
        let generation = {
            let players = playback.players.lock().await;
            match players.get(&playback.guild_id) {
                Some(player) if player.queue.is_empty() => player.generation,
                _ => return,
            }
        };

        tokio::time::sleep(IDLE_TIMEOUT).await;

        let idle = playback
            .players
            .lock()
            .await
            .get(&playback.guild_id)
            .is_some_and(|player| player.generation == generation && player.queue.is_empty());
        if idle {
            playback
                .leave("💤 Me piro, que no hay nada en la cola")
                .await;
        }
    });
}

pub async fn on_voice_state(ctx: &Context, new: &VoiceState) {
    let Some(guild_id) = new.guild_id else {
        return;
    };

    // Someone disconnected the bot by hand: forget its queue.
    if new.user_id == ctx.cache.current_user().id && new.channel_id.is_none() {
        if let Ok(players) = players(ctx).await
            && let Some(mut player) = players.lock().await.remove(&guild_id)
            && let Some(handle) = player.detach()
        {
            let _ = handle.stop();
        }
        if let Ok(manager) = manager(ctx).await {
            let _ = manager.remove(guild_id).await;
        }
        return;
    }

    if !alone(ctx, guild_id).await {
        return;
    }
    let ctx = ctx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(ALONE_TIMEOUT).await;
        if !alone(&ctx, guild_id).await {
            return;
        }
        match Playback::new(&ctx, guild_id).await {
            Ok(playback) => {
                playback
                    .leave("👋 Me piro, que me habéis dejado solo")
                    .await
            }
            Err(e) => VLogger::new(VLoggerContext::Discord)
                .error("Error leaving an empty channel", e.as_ref()),
        }
    });
}

async fn alone(ctx: &Context, guild_id: GuildId) -> bool {
    let Ok(manager) = manager(ctx).await else {
        return false;
    };
    let Some(channel) = bot_channel(&manager, guild_id).await else {
        return false;
    };

    let me = ctx.cache.current_user().id;
    let Some(guild) = ctx.cache.guild(guild_id) else {
        return false;
    };
    !guild.voice_states.values().any(|state| {
        let is_bot = state.user_id == me
            || state
                .member
                .as_ref()
                .map(|member| member.user.bot)
                .or_else(|| guild.members.get(&state.user_id).map(|m| m.user.bot))
                .unwrap_or(false);
        !is_bot && state.channel_id.map(songbird::id::ChannelId::from) == Some(channel)
    })
}

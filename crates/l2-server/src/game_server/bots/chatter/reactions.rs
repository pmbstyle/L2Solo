//! BotChatReactions. Voices, willingness, scene lifetimes and turn
//! delays are shared by global and local conversation.
use super::{
    public::{Channels, bot},
    *,
};
use l2_bot_ai_core::dialogue_policy as js;
use l2_bot_ai_planning_core::dialogue_social_memory::ReactionScene;

pub(super) struct Turn {
    pub reply: String,
    pub close: String,
    pub keep: bool,
    pub hot: bool,
}

impl Channels {
    pub(super) fn open(
        &mut self,
        s: &WorldState,
        channel: &str,
        topic: &str,
        id: i64,
        now: i64,
        seed: u64,
    ) -> Option<u32> {
        let b = bot(s, id)?;
        let cfg = &s.sim.config.bot_population;
        self.scenes
            .open_scene(
                channel,
                topic,
                id as f64,
                &b.name,
                b.phase == "hot",
                now as f64,
                cfg.chat_reactions_enabled,
                cfg.chat_reaction_chance,
                roll(seed ^ 499),
                roll(seed ^ 143),
            )
            .0
    }
    pub(super) fn busy(&mut self, id: i64, now: i64, except: Option<u32>) -> bool {
        self.scenes.is_busy(id as f64, now as f64, true, except).0
    }

    pub(super) fn exchange(
        &mut self,
        s: &mut WorldState,
        sc: &ReactionScene,
        id: i64,
        now: i64,
    ) -> Option<Turn> {
        let opener = sc.opener_id as i64;
        if id == opener
            || !self.participant(s, id)
            || self.busy(id, now, Some(sc.scene_id))
            || !self.budget.can_reply(&id.to_string(), now as f64)
        {
            return None;
        }
        let b = bot(s, id)?;
        if !js::voice_willing_to_reply(
            id as f64,
            &opener.to_string(),
            &sc.started_at.to_string(),
            &sc.channel,
            &sc.topic,
            voice::profile(b).0,
        ) {
            return None;
        }
        let seed = now as u64 ^ (id as u64).rotate_left(31);
        let hot = b.phase == "hot";
        let keep = roll(seed ^ 920) < js::voice_close_chance(voice::profile(bot(s, opener)?).0);
        let values = [
            ("name".into(), sc.opener_name.clone()),
            ("responder".into(), b.name.clone()),
        ];
        let base = format!("reaction.{}.{}", sc.channel, sc.topic);
        let reply = voice::line(s, id, &format!("{base}.reply"), &values, &[], seed)?;
        let close = voice::line(s, opener, &format!("{base}.close"), &values, &[], seed ^ 92)?;
        Some(Turn {
            reply,
            close,
            keep,
            hot,
        })
    }
}

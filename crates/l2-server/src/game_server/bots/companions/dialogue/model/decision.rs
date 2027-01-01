//! A completion can answer, request a read or reference an offered
//! order by number. Its arguments and authority stay on the server.
use super::*;
use serde::Deserialize;
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Decision {
    pub action: String,
    pub reply: String,
    pub reason: String,
    pub confidence: f64,
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub entity_id: u32,
    #[serde(default = "one")]
    pub page: u16,
    #[serde(default)]
    pub option: u16,
}
fn one() -> u16 {
    1
}
pub(super) fn schema(allow_reads: bool, orders: Option<&tools::Menu>) -> Value {
    let mut actions = vec!["say", "none"];
    if allow_reads {
        actions.extend(js::knowledge_actions());
    }
    if let Some(m) = orders {
        actions.extend(m.actions());
    }
    let mut topics = vec![""];
    topics.extend(js::knowledge_topics());
    let mut schema = json!({"type":"object","properties":{
        "action":{"type":"string","enum":actions},
        "reply":{"type":"string","maxLength":480},
        "reason":{"type":"string","maxLength":180},
        "confidence":{"type":"number","minimum":0,"maximum":1},
        "topic":{"type":"string","enum":topics},
        "query":{"type":"string","maxLength":120},
        "entityId":{"type":"integer","minimum":0},
        "page":{"type":"integer","minimum":1,"maximum":1000}},
        "required":["action","reply","reason","confidence","topic","query","entityId","page"],
        "additionalProperties":false});
    if let Some(menu) = orders {
        schema["properties"]["option"] = json!({"type":"integer","minimum":0,"maximum":menu.len()});
        schema["required"]
            .as_array_mut()
            .expect("decision schema has a required array")
            .push(json!("option"));
    }
    schema
}
impl Decision {
    pub fn parse(data: &Value) -> Option<Self> {
        let d: Self = serde_json::from_value(data.clone()).ok()?;
        if !(0.0..=1.0).contains(&d.confidence)
            || d.reason.chars().count() > 180
            || d.query.chars().count() > 120
            || d.reply.chars().count() > 480
            || !(1..=1000).contains(&d.page)
            || !d.topic.is_empty() && !js::knowledge_topics().contains(&d.topic.as_str())
        {
            return None;
        }
        if d.reply.chars().any(char::is_control) || d.query.chars().any(char::is_control) {
            return None;
        }
        if d.option > 0 {
            let tool = if d.action == "come_to_player" {
                l2_bot_ai_core::tools::Action::FollowPlayer
            } else {
                l2_bot_ai_core::tools::Action::parse(&d.action)?
            };
            return (!matches!(
                tool,
                l2_bot_ai_core::tools::Action::None | l2_bot_ai_core::tools::Action::Say
            ) && d.topic.is_empty()
                && d.query.is_empty()
                && d.entity_id == 0
                && d.page == 1)
                .then_some(d);
        }
        let permitted = match d.action.as_str() {
            "say" => {
                !d.reply.trim().is_empty()
                    && !d
                        .reply
                        .trim_start()
                        .starts_with(['.', '/', '<', '!', '#', '@', '+', '"', '~'])
            }
            "none" => d.reply.trim().is_empty(),
            "inspect_self" => matches!(
                d.topic.as_str(),
                "inventory"
                    | "equipment"
                    | "skills"
                    | "party"
                    | "goals"
                    | "clan"
                    | "relationship"
                    | "relationships"
                    | "recent_events"
                    | "clan_history"
            ),
            "lookup_game" => matches!(
                d.topic.as_str(),
                "items"
                    | "item"
                    | "npcs"
                    | "npc"
                    | "skill"
                    | "item_sources"
                    | "recipes"
                    | "recipe"
                    | "skills"
            ),
            "find_item_sources" => d.entity_id > 0 || !d.query.trim().is_empty(),
            "look_around" | "recall_event" => true,
            _ => false,
        };
        permitted.then_some(d)
    }
    pub fn signature(&self) -> (String, String, String, u32, u16) {
        let id = if self.action == "lookup_game"
            && matches!(self.topic.as_str(), "items" | "npcs" | "skills")
        {
            0
        } else {
            self.entity_id
        };
        (
            self.action.clone(),
            self.topic.clone(),
            self.query.trim().to_lowercase(),
            id,
            self.page,
        )
    }
    pub fn from_question(read: js::ReadDecision) -> Self {
        Self {
            action: read.action.into(),
            topic: read.topic.unwrap_or("").into(),
            query: read.query.unwrap_or_default(),
            page: 1,
            option: 0,
            entity_id: 0,
            reply: String::new(),
            reason: String::new(),
            confidence: 1.0,
        }
    }
}
pub(super) fn valid(data: &Value) -> bool {
    Decision::parse(data).is_some_and(|d| d.option == 0)
}
pub(super) fn with_order(data: &Value) -> bool {
    Decision::parse(data).is_some()
}
pub(super) fn final_reply(data: &Value) -> bool {
    Decision::parse(data).is_some_and(|d| matches!(d.action.as_str(), "say" | "none"))
}

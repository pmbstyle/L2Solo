//! Commands for an autonomous hunter must be addressed and affirmative.
//! Never turn an incidental "wait" or a negative sentence into an order.
use l2_bot_ai_core::tools::Action;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::game_server::bots) enum Request {
    Come,
    Hold,
    Hunt,
    Rest,
    Shop,
}
impl Request {
    pub(in crate::game_server::bots) fn parse(input: &str) -> Option<Self> {
        Some(
            match input
                .trim()
                .trim_start_matches('.')
                .trim_end_matches(['.', '!', '?'])
                .trim()
            {
                "come here"
                | "come closer"
                | "come to me"
                | "follow me"
                | "follow"
                | "follow_player"
                | "иди сюда"
                | "подойди"
                | "подойди ко мне"
                | "за мной"
                | "иди за мной" => Self::Come,
                "stay"
                | "stay here"
                | "stay_here"
                | "hold"
                | "hold here"
                | "hold position"
                | "wait here"
                | "жди"
                | "жди тут"
                | "стой"
                | "оставайся здесь"
                | "стой здесь" => Self::Hold,
                "hunt"
                | "go hunt"
                | "resume hunting"
                | "back to hunting"
                | "иди на охоту"
                | "продолжай охоту"
                | "иди качайся"
                | "качайся" => Self::Hunt,
                "rest" | "rest here" | "sit down" | "take a rest" | "отдохни" | "отдыхай"
                | "присядь" | "сядь" => Self::Rest,
                "shop"
                | "go shopping"
                | "go to town"
                | "restock"
                | "go restock"
                | "restock in town"
                | "go to town for supplies"
                | "пополнить запасы"
                | "пополни запасы"
                | "иди за припасами"
                | "сходи за припасами"
                | "иди в город" => Self::Shop,
                _ => return None,
            },
        )
    }

    pub(in crate::game_server::bots) fn action(self) -> (Action, &'static str) {
        match self {
            Self::Come => (
                Action::FollowPlayer,
                "Come to the requesting player and stop on arrival",
            ),
            Self::Hold => (Action::StayHere, "Hold this position"),
            Self::Hunt => (Action::Hunt, "Return to autonomous hunting"),
            Self::Rest => (Action::Rest, "Rest here until recovered"),
            Self::Shop => (Action::Shop, "Go to town to restock after combat"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_short_requests_control_a_visible_hunter() {
        for line in [
            "don't follow me",
            "shop where?",
            "where do you go to town?",
            "не иди за мной",
            "не надо отдыхать",
            "follow me and attack",
        ] {
            assert!(Request::parse(line).is_none(), "{line}");
        }
        assert_eq!(Request::parse("за мной!"), Some(Request::Come));
        assert_eq!(Request::parse("сходи за припасами"), Some(Request::Shop));
        assert_eq!(Request::parse(".restock"), Some(Request::Shop));
    }
}

//! PartyRequestPlanner. Keep personal targets on the requests, but group
//! direct drops by route and prey. Two different upgrades can share a pull.
use super::*;
use l2_bot_party_core::pop_planning_ext as policy;

pub(in crate::game_server::bots::living_world) fn ask(
    payer: i64,
    plan: &Value,
    old: Option<&Value>,
    budget: i64,
    worth: f64,
    now: i64,
) -> Option<Value> {
    if plan["strategy"] != "direct_drop"
        || plan["levelingRecovery"] == true
        || !matches!(plan["clanGoal"], Value::Null | Value::Bool(false))
    {
        return None;
    }
    let next = &plan["next"];
    let item = next["itemId"].as_u64()?;
    let target = plan["target"]["selfId"].as_u64()?;
    let npc = next["npcId"].as_u64()?;
    if item == 0 || item != target || npc == 0 {
        return None;
    }
    let obj = policy::req_objective_for_plan(&policy::PlanObjectiveInput {
        status: Some(plan["status"].as_str()?.into()),
        next_spot_id: Some(next["spotId"].as_str()?.into()),
        clan_party_need: None,
        plan_party_need: plan["partyNeed"].as_str().map(str::to_owned),
        requires_party: plan["requiresParty"] == true,
        strategy: Some("direct_drop".into()),
        next_item_id: item as f64,
        target_self_id: target as f64,
        next_npc_id: npc as f64,
        party_need_reason: plan["partyNeedReason"].as_str().map(str::to_owned),
        clan_id: 0.,
        clan_goal_key: None,
        party_preference: None,
    })?;
    let old = old.unwrap_or(&Value::Null);
    let state = policy::req_finalize_request(&policy::FinalizeRequestInput {
        obj_priority: Some(obj.priority.clone()),
        obj_item_id: item as f64,
        has_clan_goal_key: false,
        has_help_deal: false,
        raw_amount: 1.,
        spendable: budget.max(0) as f64,
        item_worth: worth,
        obj_objective_key: obj.objective_key.clone(),
        obj_target_id: target as f64,
        obj_reason: Some(obj.reason.clone()),
        obj_is_material: false,
        prev_status: old["status"].as_str().map(str::to_owned),
        prev_objective_key: old["objectiveKey"].as_str().map(str::to_owned),
        prev_item_id: old["itemId"].as_f64().unwrap_or_default(),
        prev_target_id: old["targetId"].as_f64().unwrap_or_default(),
        prev_is_material: old["materialParty"] == true,
        prev_attempts: old["attempts"].as_f64().unwrap_or_default(),
        prev_requested_at: old["requestedAt"].as_f64().unwrap_or_default(),
        prev_last_matched_at: old["lastMatchedAt"].as_f64(),
        timestamp: now as f64,
    });
    let mut r = json!({
        "status":obj.status,"priority":obj.priority,"objectiveKey":obj.objective_key,
        "reason":obj.reason,"partyNeedReason":obj.party_need_reason,"strategy":obj.strategy,
        "spotId":obj.spot_id,"npcId":npc,"itemId":item,"targetId":target,
        "clanId":null,"clanGoalKey":null,"partyPreference":null,
        "requestedAt":state.requested_at as i64,"planKey":null,
        "attempts":state.attempts as u32, "lastMatchedAt":state.last_matched_at.map(|m| m as i64)
    });
    if state.add_help_deal {
        r["helpDeal"] = json!({"payerId":payer,"itemId":item,"count":state.help_count as i64,"fee":state.help_fee as i64});
    }
    Some(r)
}

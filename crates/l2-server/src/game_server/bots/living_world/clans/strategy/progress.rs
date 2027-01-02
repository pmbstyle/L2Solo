//! JS-compatible progress and history. The admission clock is real time.
//! Objective progress, retry delays and stalls use the simulated world clock.
use super::*;

fn identity(row: &Value) -> String {
    policy::upgrade_key(
        num(&row["memberId"]),
        num(&row["itemId"]),
        num(&row["slot"]),
    )
}

fn same_target(left: &Value, right: &Value) -> bool {
    if left["objective"] != right["objective"] {
        return false;
    }
    let ids = |x: &Value| {
        x["target"]["upgrades"].as_array().map(|rows| {
            let mut v = rows.iter().map(identity).collect::<Vec<_>>();
            v.sort_unstable();
            v
        })
    };
    left["target"] == right["target"] || ids(left).is_some() && ids(left) == ids(right)
}

pub(super) fn refresh(strategy: &mut Value, v: &View, ledger: &Input, now: i64) {
    let target = &strategy["target"];
    let goal = &ledger.state["goal"];
    let mut achieved = num(&strategy["achievements"]["upgrades"]) as u64;
    let mut recent = values(&strategy["achievements"]["recent"])
        .iter()
        .filter_map(string)
        .collect::<VecDeque<_>>();
    let mut advanced = num(&strategy["progressAt"]).max(num(&strategy["selectedAt"])) as i64;
    let upgrades = values(&target["upgrades"])
        .iter()
        .map(|row| {
            let member = v
                .input
                .summary_input
                .members
                .iter()
                .find(|m| m.id == num(&row["memberId"]));
            let equipped = member
                .is_some_and(|m| projection::equipped(m, num(&row["itemId"]), num(&row["slot"])));
            let key = identity(row);
            if equipped && !recent.contains(&key) {
                recent.push_back(key.clone());
                achieved = achieved.saturating_add(1);
            }
            for native in [goal, &ledger.state["productionGoal"]] {
                if key == identity(&native["target"]) {
                    advanced = advanced.max(num(&native["progressAt"]) as i64)
                }
            }
            policy::ProgressUpgradeCheck {
                member_present: member.is_some(),
                equipped,
            }
        })
        .collect();
    while recent.len() > 128 {
        recent.pop_front();
    }
    let p = policy::progress(&policy::ProgressInput {
        objective: strategy["objective"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        summary_input: v.input.summary_input.clone(),
        bot_level: v.input.bot_level,
        target_level: target["level"].as_f64(),
        target_adena: num(&target["adena"]),
        target_members: num(&target["members"]),
        target_roles: values(&target["roles"]).iter().filter_map(string).collect(),
        target_hall_id: num(&target["hallId"]),
        target_source_id: string(&target["sourceId"]),
        upgrades,
        contributed: ledger.contributed as f64,
        scaled_adena_req: v.input.advance_adena_cost,
        goal_is_alliance_trial: goal["plan"]["kind"] == "alliance_trial",
        goal_progress: num(&goal["progress"]),
        goal_required: num(&goal["required"]),
        blocked_spot_ids: v.blocked.clone(),
        open_hall_ids: v.input.open_halls.iter().map(|h| h.hall_id).collect(),
    });
    if p.progress > num(&strategy["progress"]) {
        advanced = advanced.max(now)
    }
    if let Some(t) = strategy["executionBlockedAt"].as_i64()
        && num(&goal["updatedAt"]) > t as f64
        && let Some(s) = strategy.as_object_mut()
    {
        s.remove("executionBlockedAt");
    }
    strategy["progress"] = numeric(p.progress);
    strategy["progressAt"] = advanced.into();
    strategy["required"] = numeric(p.required);
    strategy["unit"] = p.unit.into();
    strategy["percent"] = p.percent.into();
    strategy["status"] = p.status.into();
    strategy["achievements"] = json!({"upgrades":achieved,"recent":recent});
}

pub(super) fn due(
    prev: Option<&Value>,
    snap: &policy::SnapshotOutput,
    cfg: &Management,
    now: i64,
) -> bool {
    let Some(p) = prev else { return true };
    policy::should_review(&policy::ShouldReviewInput {
        has_strategy: true,
        strategy_leader_key: string(&p["leaderKey"]),
        snap_leader_key: Some(snap.leader_key.clone()),
        status_status: string(&p["status"]),
        retry_at: num(&p["retryAt"]),
        last_decision_failed: p["lastDecisionFailed"] == true,
        strategy_status: string(&p["status"]),
        execution_blocked_at: num(&p["executionBlockedAt"]),
        selected_at: num(&p["selectedAt"]),
        progress_at: num(&p["progressAt"]),
        last_stall_review_at: num(&p["lastStallReviewAt"]),
        timestamp: now as f64,
        strategy_retry_ms: cfg.retry_ms as f64,
        strategy_stall_ms: cfg.stall_ms as f64,
        strategy_min_hold_ms: cfg.min_hold_ms as f64,
    })
}

pub(super) fn summary(p: &Value) -> Value {
    json!({"objective":p["objective"],"status":p["status"],"reason":p["reason"],
        "progress":p["progress"],"required":p["required"],"percent":p["percent"]})
}

pub(super) fn select(
    previous: Option<&Value>,
    view: &View,
    ledger: &Input,
    reply: &mut Reply,
    cfg: &Management,
    now: i64,
) -> Value {
    let snap = &view.snap;
    let prior = previous.unwrap_or(&Value::Null);
    let picked = reply
        .data
        .as_ref()
        .and_then(|v| snap.candidates.iter().find(|c| v["choice"] == c.id));
    if reply.data.is_some() && picked.is_none() {
        reply.failure = Some("invalid_strategy_choice");
    }
    let failed = reply.failure.is_some();
    let keep = failed && prior["status"] == "active" && prior["executionBlockedAt"].is_null();
    let mut choice = if keep {
        json!({"objective":prior["objective"],"label":prior["label"],"target":prior["target"]})
    } else {
        let c = picked.filter(|_| !failed).unwrap_or_else(|| {
            let options = snap
                .candidates
                .iter()
                .map(|c| policy::FallbackCandidate {
                    id: c.id.clone(),
                    objective: c.objective.clone(),
                })
                .collect::<Vec<_>>();
            let leader = &snap.state.leader;
            let idx = policy::fallback_index(&leader.drive, leader.traits.map(f64::from), &options);
            &snap.candidates[idx.unwrap_or(0)]
        });
        json!({"objective":c.objective,"label":c.label,"target":decision::target(&c.target)})
    };
    let same = same_target(prior, &choice);
    let mut history = values(&prior["history"]).to_vec();
    if previous.is_some() && !same {
        let mut row = summary(prior);
        row["endedAt"] = now.into();
        history.push(row);
    }
    let inferred = picked.is_some() && !failed;
    choice["version"] = 1.into();
    choice["source"] = if inferred {
        "llm".into()
    } else if same {
        prior["source"].clone()
    } else {
        "deterministic".into()
    };
    choice["reason"] = if keep {
        prior["reason"].clone()
    } else if inferred {
        reply.data.as_ref().expect("inferred choice has reply data")["reason"].clone()
    } else {
        "leader_preference".into()
    };
    choice["leaderKey"] = snap.leader_key.clone().into();
    choice["inputKey"] = snap.key.clone().into();
    for key in ["selectedAt", "progressAt"] {
        choice[key] = if same { prior[key].clone() } else { now.into() };
    }
    if same {
        choice["progress"] = prior["progress"].clone()
    }
    choice["history"] = json!(&history[history.len().saturating_sub(3)..]);
    choice["lastStallReviewAt"] = now.into();
    choice["lastDecisionAt"] = now.into();
    choice["lastDecisionFailed"] = failed.into();
    choice["failure"] = json!(reply.failure);
    choice["retryAt"] = if failed {
        now.saturating_add(cfg.retry_ms)
    } else {
        0
    }
    .into();
    choice["achievements"] = prior["achievements"].clone();
    let total = |k: &str, add: u64| {
        prior["inference"][k]
            .as_u64()
            .unwrap_or_default()
            .saturating_add(add)
    };
    choice["inference"] = json!({"requests":total("requests",reply.requests),
        "promptTokens":total("promptTokens",reply.prompt),"completionTokens":total("completionTokens",reply.completion),
        "estimatedPromptTokens":reply.estimate});
    refresh(&mut choice, view, ledger, now);
    choice
}

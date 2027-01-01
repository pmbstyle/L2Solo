//! One consistent WAL read for the clan panel, independent of both the
//! active game tick and any in-flight population checkpoint.
use super::*;
fn rows(c: &Connection, clan: i64, query: &str) -> io::Result<Vec<Value>> {
    let mut s = c.prepare_cached(query).map_err(sql_err)?;
    let items = s
        .query_map([clan], |r| r.get::<_, String>(0))
        .map_err(sql_err)?;
    items
        .map(|r| serde_json::from_str(&r.map_err(sql_err)?).map_err(io::Error::other))
        .collect()
}

impl InventoryReader {
    pub(crate) fn clan_panel(&mut self, clan: i64) -> io::Result<Option<Value>> {
        let tx = self.conn.transaction().map_err(sql_err)?;
        let result = panel(&tx, clan)?;
        tx.commit().map_err(sql_err)?;
        Ok(result)
    }
}

fn panel(c: &Connection, clan: i64) -> io::Result<Option<Value>> {
    let Some(mut overview)=rows(c,clan,"SELECT json_object('id',c.id,'name',c.name,'level',c.level,
        'leaderId',c.leaderId,'leaderName',leader.name,'crestId',c.crestId,'allyId',c.allyId,
        'allyName',c.allyName) FROM clans c LEFT JOIN characters leader ON leader.id=c.leaderId WHERE c.id=?")?.pop()
        else{return Ok(None);};
    let state: Value = serde_json::from_str(&strategy::state_json(c, clan)?).unwrap_or(Value::Null);
    let manual = managed(c, clan)?.is_some();
    let members = rows(
        c,
        clan,
        "SELECT json_object('id',m.id,'characterId',m.id,'name',m.name,'title',m.title,
        'classId',m.classId,'raceId',m.race,'level',m.level,'privileges',m.clanPrivileges,
        'kind',CASE WHEN b.characterId IS NULL THEN 'player' ELSE 'bot' END,
        'phase',COALESCE(b.phase,'player'),'activity',b.activity,'partyId',b.partyId,
        'region',b.currentRegion,'hp',b.hp,'maxHp',b.maxHp) FROM characters m
        LEFT JOIN bot_life_state b ON b.characterId=m.id WHERE m.clanId=? ORDER BY m.id",
    )?;
    let warehouse = rows(
        c,
        clan,
        "SELECT json_object('id',id,'selfId',selfId,'name',name,'kind',kind,
        'amount',amount,'enchant',enchant,'reservedAmount',reservedAmount)
        FROM clan_warehouse_items WHERE clanId=? ORDER BY id",
    )?;
    let contributions=rows(c,clan,"SELECT json_object('targetLevel',targetLevel,'entries',count(*),'amount',sum(amount))
        FROM clan_contributions WHERE clanId=? GROUP BY targetLevel ORDER BY targetLevel DESC LIMIT 12")?;
    let demands = rows(
        c,
        clan,
        "SELECT json_object('id',id,'itemId',itemId,'amount',amount,'maxPrice',maxPrice,
        'goalKey',goalKey,'status',status,'createdAt',createdAt,'updatedAt',updatedAt)
        FROM clan_market_demands WHERE clanId=? ORDER BY updatedAt DESC,id DESC LIMIT 30",
    )?;
    let actions=rows(c,clan,"SELECT json_object('id',id,'key',actionKey,'type',actionType,'status',status,
        'priority',priority,'attempt',attempt,'availableAt',availableAt,'updatedAt',updatedAt,'resolvedAt',resolvedAt,
        'reasonCode',reasonCode,'result',json(CASE WHEN json_valid(resultJson) THEN resultJson ELSE '{}' END))
        FROM clan_actions WHERE clanId=? ORDER BY updatedAt DESC,id DESC LIMIT 30")?;
    let events = rows(
        c,
        clan,
        "SELECT json_object('id',id,'type',eventType,'eventType',eventType,'goalType',goalType,
        'plan',plan,'reasonCode',reasonCode,'occurredAt',occurredAt,'at',occurredAt,
        'payload',json(CASE WHEN json_valid(payloadJson) THEN payloadJson ELSE '{}' END))
        FROM clan_goal_events WHERE clanId=? ORDER BY occurredAt DESC,id DESC LIMIT 24",
    )?;
    let operation=rows(c,clan,"SELECT json_object('id',id,'type',operationType,'status',status,
        'targetNpcId',targetNpcId,'startedAt',createdAt,'completedAt',resolvedAt,'wins',wins,'deaths',deaths,
        'memberCount',json_array_length(memberIdsJson),'members',json((SELECT json_group_array(
            json_object('characterId',p.characterId,'name',m.name,'status',p.status))
            FROM clan_operation_members p LEFT JOIN characters m ON m.id=p.characterId
            WHERE p.operationId=o.id))) FROM clan_operations o WHERE clanId=?
            ORDER BY (status='active') DESC,updatedAt DESC,id DESC LIMIT 1")?.pop();
    let history = c
        .prepare_cached(&format!(
            "{SELECT} WHERE clanId=? ORDER BY updatedAt DESC,id DESC LIMIT 20"
        ))
        .map_err(sql_err)?
        .query_map([clan], read)
        .map_err(sql_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql_err)?;
    let order = history.iter().find(|o| o.active());
    let bots = members.iter().filter(|m| m["kind"] == "bot").count();
    overview["playerManaged"] = manual.into();
    overview["automated"] = (!manual).into();
    overview["autonomous"] = (!manual).into();
    overview["memberCount"] = members.len().into();
    overview["botMembers"] = bots.into();
    overview["playerMembers"] = (members.len() - bots).into();
    overview["goal"] = state["goal"].clone();
    overview["strategy"] = state["strategy"].clone();
    overview["productionGoal"] = state["productionGoal"].clone();
    let adena = warehouse
        .iter()
        .filter(|s| s["selfId"] == 57)
        .filter_map(|s| s["amount"].as_i64())
        .fold(0i64, i64::saturating_add);
    overview["warehouse"] =
        json!({"adena":adena,"items":warehouse.len(),"revision":state["warehouseRevision"]});
    Ok(Some(
        json!({"clan":overview,"members":members,"warehouse":warehouse,"contributions":contributions,
        "demands":demands,"actions":actions,"order":order,"orderHistory":history,"operation":operation,"events":events}),
    ))
}

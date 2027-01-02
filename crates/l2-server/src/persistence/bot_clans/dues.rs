use super::*;

const HOUR: i64 = 3_600_000;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Dues {
    pub member: i64,
    pub free: i64,
    pub rate: f64,
    pub investment: f64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Transfer {
    pub member: i64,
    pub dues: i64,
    pub investment: i64,
}

struct Target {
    key: String,
    remaining: i64,
}

impl Target {
    fn current(tx: &Transaction<'_>, o: Owner, now: i64) -> io::Result<Option<Self>> {
        if o.level < 2 {
            let target = clan_level_requirement(o.level).ok_or_else(stale)?.adena;
            return Ok(Some(Self {
                key: format!("level:{}", o.level),
                remaining: target.saturating_sub(paid(tx, o)?).max(0),
            }));
        }
        // A bid is a one-off savings goal for a particular auction round.
        // Ignore stale goals as soon as the auction closes or a bid exists.
        let target=tx.prepare_cached("SELECT h.hallId,h.round,json_extract(s.stateJson,'$.nativeHallGoal.target')
            FROM clan_simulation_clans s JOIN clan_halls h ON h.hallId=json_extract(s.stateJson,'$.nativeHallGoal.hall')
            AND h.round=json_extract(s.stateJson,'$.nativeHallGoal.round')
            WHERE s.clanId=?1 AND h.ownerClanId=0 AND h.state=1 AND h.auctionEndAt>?2
            AND NOT EXISTS (SELECT 1 FROM clan_hall_bids WHERE clanId=?1)
            AND NOT EXISTS (SELECT 1 FROM clan_halls WHERE ownerClanId=?1)").map_err(sql_err)?
            .query_row([o.clan,now.div_euclid(1000)],|r| Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?)))
            .optional().map_err(sql_err)?;
        let Some((hall, round, wanted)) = target else {
            return Ok(None);
        };
        Ok(Some(Self {
            key: format!("hall:{hall}:{round}"),
            remaining: wanted.saturating_sub(available(tx, o.clan, 57)?).max(0),
        }))
    }
}

impl WorldStore {
    pub(crate) fn settle_bot_dues(
        &mut self,
        owner: Owner,
        rows: &[BotLifeRow],
        changes: &[bot_storage::Inventory<'_>],
        accounts: &[Dues],
        now: i64,
    ) -> io::Result<(Vec<(i64, ItemRecord)>, Vec<Transfer>)> {
        if rows.len() != accounts.len()
            || accounts.len() > 4
            || rows.iter().zip(accounts).any(|(b, a)| {
                b.character_id != a.member
                    || b.phase != "cold"
                    || b.party_id
                        .as_ref()
                        .is_some_and(|id| !id.starts_with("native_party_"))
                    || matches!(
                        b.activity.as_str(),
                        "raid" | "party_companion" | "pvp" | "siege"
                    )
                    || b.account_name.starts_with("bot_craft_")
            })
        {
            return Err(stale());
        }
        self.with_bot_batch(rows,&[],changes,|tx,world|{
            owner.authorize(tx,now)?;
            let mut target=Target::current(tx,owner,now)?;
            let mut result=Vec::new();
            #[cfg(feature="bots")]
            let mut reports=Vec::new();
            for (b,a) in rows.iter().zip(accounts) {
                let id=b.character_id;
                let member=tx.prepare_cached("SELECT clanId FROM characters WHERE id=?").map_err(sql_err)?
                    .query_row([id],|r|r.get::<_,i64>(0)).map_err(sql_err)?;
                if member!=owner.clan {return Err(stale());}
                let cursor=tx.prepare_cached("SELECT highWater,contributed,investedIn,settledAt
                    FROM bot_clan_dues WHERE clanId=? AND characterId=?").map_err(sql_err)?
                    .query_row(params![owner.clan,id],|r|Ok((
                        Earnings{wealth:r.get(0)?,contributed:r.get(1)?},r.get::<_,Option<String>>(2)?,r.get::<_,i64>(3)?)))
                    .optional().map_err(sql_err)?;
                // A repeated pass, even across restart, cannot charge the
                // same hour twice. Rebase an accelerated clock on rewind.
                if let Some((_,_,then))=&cursor && now.saturating_sub(*then)<HOUR {
                    if now<*then {
                        tx.execute("UPDATE bot_clan_dues SET settledAt=? WHERE clanId=? AND characterId=?",params![now,owner.clan,id]).map_err(sql_err)?;
                    }
                    continue;
                }
                let (mark,mut invested)=cursor.map_or((None,None),|(m,k,_)|(Some(m),k));
                let short=target.as_ref().filter(|g|invested.as_deref()!=Some(g.key.as_str())).map_or(0,|g|g.remaining);
                let payment=contribution::settle(mark,b.adena,a.free,a.rate,a.investment,short);
                let amount=payment.total();
                if let Some(goal)=&mut target {
                    if payment.investment>0 { invested=Some(goal.key.clone()); }
                    goal.remaining=(goal.remaining-amount).max(0);
                }
                if amount>0 {
                    if tx.execute("UPDATE bot_life_state SET adena=adena-?1 WHERE characterId=?2 AND adena>=?1",
                        params![amount,id]).map_err(sql_err)?!=1{return Err(stale());}
                    credit(tx,world,owner.clan,amount,now)?;
                    let key=format!("clan:{}:dues:{id}:{now}",owner.clan);
                    ledger(tx,owner.clan,id,57,amount,"clan_dues",&key,now)?;
                    #[cfg(feature="bots")]
                    if id!=owner.leader && amount>=1000 && amount.saturating_mul(100)>=b.adena {
                        reports.push(social::Report {
                            episode:key.clone(),at:now,kind:"resources_received",
                            witness:owner.leader,observer:owner.clan,
                            subject:id,actor:owner.clan,
                            responsibility:"cooperation",authorised:false,
                        });
                    }
                    if owner.level<2 {
                        let reason=if payment.investment>0 {"investment"}else{"dues"};
                        tx.prepare_cached("INSERT INTO clan_contributions(clanId,characterId,targetLevel,amount,source,resolveKey,createdAt)
                            VALUES(?,?,?,?,?,?,?)").map_err(sql_err)?.execute(params![owner.clan,id,owner.level,amount,reason,key,now]).map_err(sql_err)?;
                    }
                    result.push(Transfer{member:id,dues:payment.dues,investment:payment.investment});
                }
                tx.prepare_cached("INSERT INTO bot_clan_dues(clanId,characterId,highWater,contributed,investedIn,settledAt)
                    VALUES(?,?,?,?,?,?) ON CONFLICT(clanId,characterId) DO UPDATE SET highWater=excluded.highWater,
                    contributed=excluded.contributed,investedIn=excluded.investedIn,settledAt=excluded.settledAt").map_err(sql_err)?
                    .execute(params![owner.clan,id,payment.mark.wealth,payment.mark.contributed,invested,now]).map_err(sql_err)?;
            }
            #[cfg(feature="bots")]
            social::persist(tx,&reports,now)?;
            Ok(result)
        })
    }
}

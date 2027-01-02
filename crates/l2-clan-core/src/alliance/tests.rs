use super::{Action::*, *};
fn loyalty() -> Quest {
    let mut q = Quest::new(1, 10);
    for (slot, id) in [2, 3, 4].into_iter().enumerate() {
        q.advance(1, Assign { slot, id }, 20).unwrap();
    }
    q.advance(1, ChooseBlood(2), 30).unwrap();
    q.advance(1, Ritual, 40).unwrap();
    assert_eq!(q.stage, Stage::Loyalty);
    assert!(q.members[0].blood);
    q
}
fn gathering() -> Quest {
    let mut q = loyalty();
    for id in 2..=4 {
        assert_eq!(q.duty(id, 50), Some(Duty::Altar));
        assert!(q.advance(id, Pledge, 50).unwrap().sacrifice);
        assert!(q.advance(id, Pledge, 50).is_err());
        if id < 4 {
            assert_eq!(q.duty(id, 55), Some(Duty::WaitForRitual));
            assert_eq!(q.advance(id, Deliver, 60), Err(Refusal::RitualIncomplete));
        }
    }
    for id in 2..=4 {
        assert_eq!(q.duty(id, 70), Some(Duty::Return));
        assert!(q.advance(1, Poison, 80).is_err());
        assert_eq!(q.advance(id, Deliver, 80).unwrap().items.len(), 2);
        assert!(q.advance(id, Deliver, 90).is_err());
    }
    assert_eq!(q.advance(1, Poison, 100).unwrap().items[0].amount, -3);
    q
}
#[test]
fn assignments_are_distinct_and_stock_cannot_bypass_the_ritual() {
    let mut q = Quest::new(1, 1);
    for id in [0, 1, -1] {
        assert!(q.advance(1, Assign { slot: 0, id }, 5).is_err());
    }
    for (slot, id) in [2, 3, 2].into_iter().enumerate() {
        q.advance(1, Assign { slot, id }, 10).unwrap();
    }
    assert_eq!(q.selection, [0, 3, 2]);
    assert!(q.advance(1, Ritual, 30).is_err());
    assert!(q.advance(1, ChooseBlood(4), 30).is_err());
    assert!(q.advance(3, Assign { slot: 0, id: 4 }, 30).is_err());
    q.advance(1, Assign { slot: 0, id: 4 }, 30).unwrap();
    q.advance(1, Ritual, 40).unwrap();
    assert_eq!(q.blood_id, 2);
    assert_eq!(q.members[2].npc_id, 576);
    for op in [Poison, Finish, Cure, Pledge, Deliver] {
        assert!(q.advance(1, op, 50).is_err());
    }
    assert!(q.advance(3, Fail, 50).is_err());
    assert!(q.advance(1, Fail, 50).unwrap().cleanup);
    assert!(!q.stage.active());
}

fn chest(token: &str, object: u32, npc: u32) -> Action<'_> {
    Chest {
        token,
        object,
        npc,
        roll: 0.99,
    }
}

#[test]
fn four_wins_only_from_distinct_matching_owner_and_attempt_then_deliver() {
    let mut q = gathering();
    for (id, h) in (2..=4).zip(ALLIANCE_HERBS) {
        assert_eq!(q.duty(id, 110), Some(Duty::Herb(h.npc_id)));
        assert!(q.advance(id, Kill { npc: 42, roll: 0.1 }, 110).is_err());
        assert_eq!(
            q.advance(
                id,
                Kill {
                    npc: h.npc_id,
                    roll: 0.35
                },
                110
            ),
            Err(Refusal::NoDrop)
        );
        assert_eq!(
            q.advance(
                id,
                Kill {
                    npc: h.npc_id,
                    roll: 0.349
                },
                110
            )
            .unwrap()
            .items[0]
                .id,
            h.item_id
        );
        assert!(
            q.advance(
                id,
                Kill {
                    npc: h.npc_id,
                    roll: 0.01
                },
                110
            )
            .is_err()
        );
    }
    let begin = Action::Chests {
        rolls: [0.1, 0.2, 0.3, 0.4, 0.5],
    };
    assert_eq!(q.duty(2, 200), Some(Duty::StartChests));
    assert!(q.advance(3, begin, 200).is_err());
    assert!(q.advance(2, begin, 200).unwrap().items.is_empty());
    assert!(q.advance(2, begin, 201).is_err());
    let end = 200 + CHEST_MS;
    assert!(q.advance(2, chest("10:1", 1, 5173), end).is_err());
    assert_eq!(
        q.advance(2, begin, end).unwrap().items,
        vec![Item {
            owner: 2,
            id: 57,
            amount: -10000
        }]
    );
    let winners = q.chests.as_ref().unwrap().winning_types.clone().unwrap();
    let winning = winners[0];
    let losing = (5173..=5177).find(|id| !winners.contains(id)).unwrap();
    assert!(q.advance(2, chest("10:1", 1, winning), end).is_err());
    assert!(q.advance(3, chest("10:2", 1, winning), end).is_err());
    q.advance(2, chest("10:2", 1, losing), end).unwrap();
    assert!(q.advance(2, chest("10:2", 1, winning), end).is_err());
    assert_eq!(q.chests.as_ref().unwrap().bingo, 0);
    for id in 2..=5 {
        assert_eq!(q.duty(2, end), Some(Duty::HuntChests));
        assert!(q.advance(2, Blood, end).is_err());
        q.advance(2, chest("10:2", id, winning), end).unwrap();
    }
    let now = end + CHEST_MS;
    assert_eq!(q.duty(2, now), Some(Duty::ClaimBlood));
    assert!(q.advance(2, begin, now).is_err());
    q.advance(2, Blood, now).unwrap();
    assert!(q.advance(2, Blood, now).is_err());
    for id in 2..=4 {
        assert_eq!(q.duty(id, now), Some(Duty::Return));
        assert!(q.advance(1, Cure, now).is_err());
        assert_eq!(
            q.advance(id, Deliver, now).unwrap().items.len(),
            if id == 2 { 4 } else { 2 }
        );
        assert_eq!(q.duty(id, now), Some(Duty::GuardLeader));
    }
    let cure = q.advance(1, Cure, now).unwrap();
    assert_eq!(cure.items.len(), 7);
    assert!(q.poisoned(now));
    q.advance(1, Drink, now).unwrap();
    assert!(!q.poisoned(now));
    assert!(q.advance(1, Drink, now).is_err());
    assert!(q.advance(1, Finish, now).unwrap().reward_sp);
    assert!(q.advance(1, Finish, now).is_err());
    assert!(!q.stage.active());
}

#[test]
fn expiry_is_absolute_and_only_failure_can_change_the_record() {
    let mut q = gathering();
    let cutoff = 100 + i64::from(ALLIANCE_POISON_DURATION_MS);
    assert!(!q.expired(cutoff - 1));
    assert!(q.expired(cutoff));
    let before = q.clone();
    assert_eq!(
        q.advance(
            2,
            Kill {
                npc: 685,
                roll: 0.0
            },
            cutoff
        ),
        Err(Refusal::Expired)
    );
    assert_eq!(q, before);
    assert!(q.advance(1, Fail, cutoff).unwrap().cleanup);
}

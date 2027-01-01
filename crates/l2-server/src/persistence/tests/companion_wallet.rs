//! Player inventory meets a companion's durable wallet. Check both
//! ledgers after normal settlement, client retries and failed transfers.
use super::*;

fn wallet(s: &WorldStore, id: i64, offered: i64) -> CompanionWallet {
    let balance = s
        .conn
        .query_row(
            "SELECT adena FROM bot_life_state WHERE characterId=?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    CompanionWallet { balance, offered }
}

fn fund(s: &WorldStore, id: i64, amount: i64) {
    s.conn.execute("INSERT INTO bot_life_state(characterId, activity, adena) VALUES (?1, 'party_companion', ?2)", params![id, amount]).unwrap();
}

#[test]
fn exchange_items_and_net_adena_once_and_never_create_a_physical_bot_stack() {
    let (_dir, mut s, player, bot) = trade_fixture("companion-wallet");
    fund(&s, bot, 4000);
    let money = trade_add_stack(&mut s, player, 57, 1_100, true);
    let herb = trade_add_stack(&mut s, player, 1060, 8, true);
    let dagger = trade_add_stack(&mut s, bot, 10, 1, false);
    let pay = [
        trade_line(money, 57, 50, 0, true),
        trade_line(herb, 1060, 3, 0, true),
    ];
    let sale = [trade_line(dagger, 10, 1, 0, false)];
    let original = wallet(&s, bot, 400);
    assert_eq!(
        s.settle_companion_trade(player, bot, &pay, &sale, 100_000., original),
        Ok(3650)
    );
    assert_eq!(wallet(&s, bot, 0).balance, 3650);
    assert_eq!(trade_item_total(&s, bot, 57), 0);
    assert_eq!(trade_item_total(&s, player, 57), 1450);
    assert_eq!(trade_item_total(&s, player, 1060), 5);
    assert_eq!(trade_item_total(&s, bot, 1060), 3);
    assert_eq!(trade_item_total(&s, player, 10), 1);
    assert_eq!(trade_item_total(&s, bot, 10), 0);
    // Even if both physical offers remain independently valid, a second
    // commit with a stale wallet must roll back the player's outgoing rows.
    assert_eq!(
        s.settle_companion_trade(player, bot, &pay, &[], 100_000., original),
        Err(PlayerTradeFailure::ItemChanged)
    );
    assert_eq!(trade_item_total(&s, player, 57), 1450);
    assert_eq!(trade_item_total(&s, player, 1060), 5);
    assert_eq!(wallet(&s, bot, 0).balance, 3650);
    let current = wallet(&s, bot, 0);
    assert_eq!(
        s.settle_companion_trade(player, bot, &pay[..1], &[], 100_000., current),
        Ok(3700)
    );
    assert_eq!(trade_item_total(&s, player, 57), 1400);
    assert_eq!(wallet(&s, bot, 0).balance, 3700);
    assert_eq!(trade_item_total(&s, bot, 57), 0);
}

#[test]
fn reject_wallet_overflow_item_substitution_and_capacity_failures_atomically() {
    let (_dir, mut s, player, bot) = trade_fixture("companion-rollback");
    let cap = l2_economy_verified::MAX_ADENA as i64;
    fund(&s, bot, cap);
    let coin = trade_add_stack(&mut s, player, 57, 1_100, true);
    let payment = [trade_line(coin, 57, 1, 0, true)];
    let dagger = trade_add_stack(&mut s, bot, 10, 1, false);
    let sale = [trade_line(dagger, 10, 1, 0, false)];
    let w = wallet(&s, bot, 0);
    assert_eq!(
        s.settle_companion_trade(player, bot, &payment, &sale, 20_000., w),
        Err(PlayerTradeFailure::StackOverflow)
    );
    let w = wallet(&s, bot, 20);
    assert_eq!(
        s.settle_companion_trade(player, bot, &payment, &sale, 10., w),
        Err(PlayerTradeFailure::WeightLimit)
    );
    let stale = [trade_line(dagger, 10, 1, 1, false)];
    assert_eq!(
        s.settle_companion_trade(player, bot, &payment, &stale, 20_000., w),
        Err(PlayerTradeFailure::ItemChanged)
    );
    let bad = [trade_line(dagger, 57, 1, 0, true)];
    assert!(
        s.settle_companion_trade(player, bot, &[], &bad, 20_000., w)
            .is_err()
    );
    assert_eq!(trade_item_total(&s, player, 57), 1100);
    assert_eq!(trade_item_total(&s, bot, 57), 0);
    assert_eq!(trade_item_total(&s, bot, 10), 1);
    assert_eq!(wallet(&s, bot, 0).balance, cap);
}

#[test]
fn create_a_new_player_stack_from_a_gift_and_check_its_limit_on_each_side() {
    let (_dir, mut s, player, bot) = trade_fixture("companion-coin");
    fund(&s, bot, 2000);
    let w = wallet(&s, bot, 2001);
    assert_eq!(
        s.settle_companion_trade(player, bot, &[], &[], 100_000., w),
        Err(PlayerTradeFailure::InvalidTrade)
    );
    let w = wallet(&s, bot, 100);
    assert_eq!(
        s.settle_companion_trade(player, bot, &[], &[], 100_000., w),
        Ok(1900)
    );
    assert_eq!(trade_item_total(&s, player, 57), 100);
    let cap = l2_economy_verified::MAX_ADENA as i64;
    s.conn
        .execute(
            "UPDATE items SET amount=?1 WHERE characterId=?2 AND selfId=57",
            params![cap, player],
        )
        .unwrap();
    let w = wallet(&s, bot, 1);
    assert_eq!(
        s.settle_companion_trade(player, bot, &[], &[], 100_000., w),
        Err(PlayerTradeFailure::StackOverflow)
    );
    assert_eq!(trade_item_total(&s, player, 57), cap);
    assert_eq!(wallet(&s, bot, 0).balance, 1900);
}

#[test]
fn companion_reserve_is_rechecked_before_crediting_either_side() {
    let (_dir, mut s, player, bot) = trade_fixture("companion-reserve");
    fund(&s, bot, 1200);
    let money = trade_add_stack(&mut s, player, 57, 1200, true);
    let goods = trade_add_stack(&mut s, bot, 1060, 5, true);
    let sale = [trade_line(goods, 1060, 1, 0, true)];
    for (sent, offered) in [(201, 200), (200, 201)] {
        let payment = [trade_line(money, 57, sent, 0, true)];
        let w = wallet(&s, bot, offered);
        assert_eq!(
            s.settle_companion_trade(player, bot, &payment, &sale, 100_000., w),
            Err(PlayerTradeFailure::ItemChanged)
        );
        assert_eq!(trade_item_total(&s, player, 57), 1200);
        assert_eq!(wallet(&s, bot, 0).balance, 1200);
        assert_eq!(trade_item_total(&s, bot, 1060), 5);
    }
    let payment = [trade_line(money, 57, 200, 0, true)];
    let w = wallet(&s, bot, 200);
    assert_eq!(
        s.settle_companion_trade(player, bot, &payment, &sale, 100_000., w),
        Ok(1200)
    );
    assert_eq!(trade_item_total(&s, player, 57), 1200);
    assert_eq!(trade_item_total(&s, player, 1060), 1);
}

//! LiteSVM integration tests: spot FPMM, self-hedging perps, funding, jump margin,
//! liquidation, manipulation resistance, resolution and settlement.
use {
    anchor_lang::{
        prelude::Pubkey, solana_program::instruction::Instruction, AccountDeserialize,
        InstructionData, ToAccountMetas,
    },
    anchor_spl::associated_token::get_associated_token_address,
    litesvm::LiteSVM,
    oddsline::{accounts as acc, instruction as ix, state::*, constants::*},
    solana_clock::Clock,
    solana_keypair::Keypair,
    solana_message::{Message, VersionedMessage},
    solana_signer::Signer,
    solana_transaction::versioned::VersionedTransaction,
};

const USDC: u64 = 1_000_000;
const DAY: i64 = 86_400;

fn sys() -> Pubkey { anchor_lang::solana_program::system_program::ID }
fn tok() -> Pubkey { anchor_spl::token::ID }
fn ata_prog() -> Pubkey { anchor_spl::associated_token::ID }

struct Env {
    svm: LiteSVM,
    pid: Pubkey,
    admin: Keypair,
    config: Pubkey,
    mint: Pubkey,
}

impl Env {
    fn new() -> Self {
        let pid = oddsline::id();
        let mut svm = LiteSVM::new();
        let bytes = include_bytes!(concat!(env!("CARGO_TARGET_TMPDIR"), "/../deploy/oddsline.so"));
        svm.add_program(pid, bytes).unwrap();
        let admin = Keypair::new();
        svm.airdrop(&admin.pubkey(), 100_000_000_000).unwrap();
        let config = Pubkey::find_program_address(&[CONFIG_SEED], &pid).0;
        let mint = Pubkey::find_program_address(&[USDC_SEED], &pid).0;
        let mut e = Env { svm, pid, admin, config, mint };
        e.set_time(1_800_000_000);
        let a = e.admin.pubkey();
        e.send(
            &[e.ix(ix::InitConfig { fee_bps: 30 }.data(), acc::InitConfig {
                admin: a, config, usdc_mint: mint, token_program: tok(), system_program: sys(),
            }.to_account_metas(None))],
            &[&e.admin.insecure_clone()],
        ).unwrap();
        e
    }

    fn ix(&self, data: Vec<u8>, metas: Vec<anchor_lang::solana_program::instruction::AccountMeta>) -> Instruction {
        Instruction::new_with_bytes(self.pid, &data, metas)
    }

    fn send(&mut self, ixs: &[Instruction], signers: &[&Keypair]) -> Result<(), String> {
        self.svm.expire_blockhash();
        let bh = self.svm.latest_blockhash();
        let msg = Message::new_with_blockhash(ixs, Some(&signers[0].pubkey()), &bh);
        let tx = VersionedTransaction::try_new(VersionedMessage::Legacy(msg), signers).unwrap();
        self.svm.send_transaction(tx).map(|_| ()).map_err(|e| format!("{:?}\n{}", e.err, e.meta.logs.join("\n")))
    }

    fn now(&self) -> i64 { self.svm.get_sysvar::<Clock>().unix_timestamp }

    fn set_time(&mut self, ts: i64) {
        let mut c = self.svm.get_sysvar::<Clock>();
        c.unix_timestamp = ts;
        c.slot += 1;
        self.svm.set_sysvar(&c);
    }

    fn advance(&mut self, secs: i64) { let t = self.now(); self.set_time(t + secs); }

    fn user(&mut self, usdc: u64) -> Keypair {
        let k = Keypair::new();
        self.svm.airdrop(&k.pubkey(), 10_000_000_000).unwrap();
        let ata = get_associated_token_address(&k.pubkey(), &self.mint);
        let mut left = usdc;
        while left > 0 {
            let amt = left.min(FAUCET_MAX);
            let i = self.ix(ix::Faucet { amount: amt }.data(), acc::Faucet {
                user: k.pubkey(), config: self.config, usdc_mint: self.mint, user_usdc: ata,
                token_program: tok(), associated_token_program: ata_prog(), system_program: sys(),
            }.to_account_metas(None));
            self.send(&[i], &[&k]).unwrap();
            left -= amt;
        }
        k
    }

    fn ata(&self, k: &Pubkey) -> Pubkey { get_associated_token_address(k, &self.mint) }

    fn balance(&self, token_acc: &Pubkey) -> u64 {
        let a = self.svm.get_account(token_acc).unwrap();
        u64::from_le_bytes(a.data[64..72].try_into().unwrap())
    }

    fn get<T: AccountDeserialize>(&self, k: &Pubkey) -> T {
        let a = self.svm.get_account(k).unwrap();
        T::try_deserialize(&mut a.data.as_slice()).unwrap()
    }

    fn market_pda(&self, id: u64) -> Pubkey {
        Pubkey::find_program_address(&[MARKET_SEED, &id.to_le_bytes()], &self.pid).0
    }
    fn vault_pda(&self, m: &Pubkey) -> Pubkey {
        Pubkey::find_program_address(&[VAULT_SEED, m.as_ref()], &self.pid).0
    }
    fn holding_pda(&self, m: &Pubkey, u: &Pubkey) -> Pubkey {
        Pubkey::find_program_address(&[HOLDING_SEED, m.as_ref(), u.as_ref()], &self.pid).0
    }
    fn lp_pda(&self, m: &Pubkey, u: &Pubkey) -> Pubkey {
        Pubkey::find_program_address(&[LP_SEED, m.as_ref(), u.as_ref()], &self.pid).0
    }
    fn pos_pda(&self, m: &Pubkey, u: &Pubkey, side: u8) -> Pubkey {
        Pubkey::find_program_address(&[POSITION_SEED, m.as_ref(), u.as_ref(), &[side]], &self.pid).0
    }

    fn create_market(&mut self, creator: &Keypair, p: u64, close_in: i64, window: i64, pool: u64, cash: u64) -> Pubkey {
        let cfg: Config = self.get(&self.config);
        let m = self.market_pda(cfg.market_count);
        let i = self.ix(ix::CreateMarket {
            question: "Demo: will the test event happen?".into(),
            close_ts: self.now() + close_in, hazard_window: window, initial_prob: p,
            seed_pool: pool, seed_cash: cash,
        }.data(), acc::CreateMarket {
            creator: creator.pubkey(), config: self.config, market: m, vault: self.vault_pda(&m),
            usdc_mint: self.mint, creator_usdc: self.ata(&creator.pubkey()),
            lp_position: self.lp_pda(&m, &creator.pubkey()), token_program: tok(), system_program: sys(),
        }.to_account_metas(None));
        self.send(&[i], &[creator]).unwrap();
        m
    }

    fn trade_accs(&self, m: &Pubkey, u: &Keypair) -> Vec<anchor_lang::solana_program::instruction::AccountMeta> {
        acc::Trade {
            user: u.pubkey(), market: *m, vault: self.vault_pda(m), user_usdc: self.ata(&u.pubkey()),
            holding: self.holding_pda(m, &u.pubkey()), token_program: tok(), system_program: sys(),
        }.to_account_metas(None)
    }

    fn buy(&mut self, m: &Pubkey, u: &Keypair, side: u8, amount: u64) -> Result<(), String> {
        let i = self.ix(ix::Buy { side, amount, min_out: 0 }.data(), self.trade_accs(m, u));
        self.send(&[i], &[u])
    }

    fn sell(&mut self, m: &Pubkey, u: &Keypair, side: u8, shares: u64) -> Result<(), String> {
        let i = self.ix(ix::Sell { side, shares, min_out: 0 }.data(), self.trade_accs(m, u));
        self.send(&[i], &[u])
    }

    fn open(&mut self, m: &Pubkey, u: &Keypair, side: u8, size: u64, collateral: u64) -> Result<(), String> {
        let limit = if side == SIDE_YES { 1_000_000 } else { 0 };
        let i = self.ix(ix::OpenPosition { side, size, collateral, limit_price: limit }.data(), acc::OpenPosition {
            user: u.pubkey(), market: *m, vault: self.vault_pda(m), user_usdc: self.ata(&u.pubkey()),
            position: self.pos_pda(m, &u.pubkey(), side), token_program: tok(), system_program: sys(),
        }.to_account_metas(None));
        self.send(&[i], &[u])
    }

    fn manage_accs(&self, m: &Pubkey, u: &Keypair, side: u8) -> Vec<anchor_lang::solana_program::instruction::AccountMeta> {
        acc::ManagePosition {
            user: u.pubkey(), market: *m, vault: self.vault_pda(m), user_usdc: self.ata(&u.pubkey()),
            position: self.pos_pda(m, &u.pubkey(), side), token_program: tok(),
        }.to_account_metas(None)
    }

    fn close(&mut self, m: &Pubkey, u: &Keypair, side: u8) -> Result<(), String> {
        let limit = if side == SIDE_YES { 0 } else { 1_000_000 };
        let i = self.ix(ix::ClosePosition { limit_price: limit }.data(), self.manage_accs(m, u, side));
        self.send(&[i], &[u])
    }

    fn poke(&mut self, m: &Pubkey, payer: &Keypair) {
        let i = self.ix(ix::Poke {}.data(), acc::Poke { market: *m }.to_account_metas(None));
        self.send(&[i], &[payer]).unwrap();
    }

    fn liquidate(&mut self, m: &Pubkey, liq: &Keypair, owner: &Pubkey, side: u8) -> Result<(), String> {
        let i = self.ix(ix::Liquidate {}.data(), acc::Liquidate {
            liquidator: liq.pubkey(), market: *m, vault: self.vault_pda(m), liquidator_usdc: self.ata(&liq.pubkey()),
            owner: *owner, owner_usdc: self.ata(owner), position: self.pos_pda(m, owner, side), token_program: tok(),
        }.to_account_metas(None));
        self.send(&[i], &[liq])
    }

    fn resolve(&mut self, m: &Pubkey, resolver: &Keypair, outcome: u8) -> Result<(), String> {
        let i = self.ix(ix::Resolve { outcome }.data(), acc::Resolve { resolver: resolver.pubkey(), market: *m }.to_account_metas(None));
        self.send(&[i], &[resolver])
    }

    fn market(&self, m: &Pubkey) -> Market { self.get(m) }

    /// The vault token balance must equal the market's internal liabilities exactly,
    /// and outstanding YES and NO shares must match (complete sets).
    fn check_invariants(&self, m: &Pubkey) {
        let mk = self.market(m);
        assert_eq!(self.balance(&self.vault_pda(m)), mk.required_balance(), "vault balance invariant");
        if mk.status == STATUS_OPEN {
            assert_eq!(
                mk.pool_yes + mk.inv_yes + mk.vault_yes + mk.holders_yes,
                mk.pool_no + mk.inv_no + mk.vault_no + mk.holders_no,
                "complete-set invariant"
            );
            let net = mk.long_oi as i64 - mk.short_oi as i64;
            assert_eq!(mk.hedge, net, "vault hedge == net perp skew");
            assert_eq!(mk.vault_yes as i64 - mk.vault_no as i64, net, "vault holds exactly the hedge");
        }
    }
}

#[test]
fn market_creation_sets_initial_odds() {
    let mut e = Env::new();
    let lp = e.user(5_000 * USDC);
    let m = e.create_market(&lp, 600_000, 10 * DAY, 2 * DAY, 1_000 * USDC, 1_000 * USDC);
    let mk = e.market(&m);
    assert!((mk.spot() as i64 - 600_000).abs() <= 1);
    assert_eq!(mk.mark, mk.spot());
    assert_eq!(mk.lp_shares, 1_000 * USDC);
    assert_eq!(e.balance(&e.ata(&lp.pubkey())), 3_000 * USDC);
    assert_eq!(mk.equity(), 1_000 * USDC as i128);
    assert_eq!(mk.inv_yes, 1_000 * USDC - mk.pool_yes);
    e.check_invariants(&m);
}

#[test]
fn spot_buy_sell_moves_price_and_keeps_invariants() {
    let mut e = Env::new();
    let lp = e.user(5_000 * USDC);
    let alice = e.user(1_000 * USDC);
    let m = e.create_market(&lp, 500_000, 10 * DAY, 2 * DAY, 1_000 * USDC, 1_000 * USDC);
    e.buy(&m, &alice, SIDE_YES, 200 * USDC).unwrap();
    let mk = e.market(&m);
    assert!(mk.spot() > 580_000, "buying YES raises its probability: {}", mk.spot());
    let h: Holding = e.get(&e.holding_pda(&m, &alice.pubkey()));
    assert!(h.yes > 200 * USDC);
    e.check_invariants(&m);
    e.sell(&m, &alice, SIDE_YES, h.yes).unwrap();
    let after = e.balance(&e.ata(&alice.pubkey()));
    assert!(after < 1_000 * USDC && after > 990 * USDC, "round trip costs only fees: {after}");
    e.check_invariants(&m);
    assert!(e.market(&m).pool_fees > 0);
}

#[test]
fn mark_resists_same_second_manipulation() {
    let mut e = Env::new();
    let lp = e.user(5_000 * USDC);
    let whale = e.user(5_000 * USDC);
    let m = e.create_market(&lp, 500_000, 10 * DAY, 2 * DAY, 1_000 * USDC, 1_000 * USDC);
    e.buy(&m, &whale, SIDE_YES, 3_000 * USDC).unwrap();
    let mk = e.market(&m);
    assert!(mk.spot() > 900_000);
    assert_eq!(mk.mark, 500_000, "same-second spot push does not move the mark");
    e.advance(600);
    e.poke(&m, &whale);
    let mk = e.market(&m);
    assert_eq!(mk.mark, 520_000, "one update moves the mark at most 2 points");
}

#[test]
fn perps_are_self_hedged_and_pay_funding() {
    let mut e = Env::new();
    let lp = e.user(30_000 * USDC);
    let alice = e.user(1_000 * USDC);
    let bob = e.user(1_000 * USDC);
    let m = e.create_market(&lp, 500_000, 10 * DAY, 2 * DAY, 20_000 * USDC, 5_000 * USDC);

    // Alice: long 1,000 YES-probability shares at ~0.50 with 100 USDC => 5x on jump risk.
    e.open(&m, &alice, SIDE_YES, 1_000 * USDC, 110 * USDC).unwrap();
    let mk = e.market(&m);
    assert_eq!(mk.long_oi, 1_000 * USDC);
    assert_eq!(mk.hedge, 1_000 * USDC as i64);
    e.check_invariants(&m);

    // Bob shorts 400: the vault sells 400 of its YES hedge.
    e.open(&m, &bob, SIDE_NO, 400 * USDC, 100 * USDC).unwrap();
    assert_eq!(e.market(&m).hedge, 600 * USDC as i64);
    e.check_invariants(&m);

    // Over-leverage is rejected (needs 20% of jump risk).
    let carol = e.user(1_000 * USDC);
    assert!(e.open(&m, &carol, SIDE_YES, 1_000 * USDC, 50 * USDC).unwrap_err().contains("InsufficientMargin"));

    // 10 hours pass: longs are the majority, so they pay funding.
    e.advance(10 * 3600);
    e.poke(&m, &alice);
    let mk = e.market(&m);
    assert!(mk.cum_funding_long > 0 && mk.cum_funding_short == 0);
    let p: Position = e.get(&e.pos_pda(&m, &alice.pubkey(), SIDE_YES));
    let owed = mk.funding_owed(&p);
    // 0.2%/h * skew 600/1400 * 10h * 1000 shares ~= 8.57 USDC
    assert!(owed > 8 * USDC && owed < 9 * USDC, "funding owed {owed}");

    let before = e.balance(&e.ata(&alice.pubkey()));
    e.close(&m, &alice, SIDE_YES).unwrap();
    let got = e.balance(&e.ata(&alice.pubkey())) - before;
    assert!(got > 80 * USDC && got < 101 * USDC, "alice gets collateral - funding - fees +/- pnl: {got}");
    let mk = e.market(&m);
    assert_eq!(mk.hedge, -(400 * USDC as i64), "vault now hedges Bob's short with NO shares");
    e.check_invariants(&m);
    e.close(&m, &bob, SIDE_NO).unwrap();
    let mk = e.market(&m);
    assert_eq!((mk.long_oi, mk.short_oi, mk.hedge, mk.trader_collateral), (0, 0, 0, 0));
    e.check_invariants(&m);
}

#[test]
fn leverage_decays_near_resolution() {
    let mut e = Env::new();
    let lp = e.user(30_000 * USDC);
    let alice = e.user(2_000 * USDC);
    let m = e.create_market(&lp, 500_000, 10 * DAY, 2 * DAY, 20_000 * USDC, 5_000 * USDC);
    // 1 day before close, hazard = 50% => IM = 60% of jump risk (max ~1.67x).
    e.advance(9 * DAY);
    let err = e.open(&m, &alice, SIDE_YES, 1_000 * USDC, 150 * USDC).unwrap_err();
    assert!(err.contains("InsufficientMargin"), "{err}");
    e.open(&m, &alice, SIDE_YES, 1_000 * USDC, 320 * USDC).unwrap();
    // A position that was fine at open becomes liquidatable as close approaches (MM -> 100%).
    let liq = e.user(1 * USDC);
    assert!(e.liquidate(&m, &liq, &alice.pubkey(), SIDE_YES).unwrap_err().contains("NotLiquidatable"));
    e.advance(DAY - 3600); // 1h before close: MM = 95.5% of jump risk
    e.liquidate(&m, &liq, &alice.pubkey(), SIDE_YES).unwrap();
    assert!(e.balance(&e.ata(&liq.pubkey())) > 1 * USDC, "liquidator earned a reward");
    assert!(e.balance(&e.ata(&alice.pubkey())) > 1_600 * USDC, "owner got the rest of her equity back");
    e.check_invariants(&m);
}

#[test]
fn price_drop_liquidates_leveraged_long() {
    let mut e = Env::new();
    let lp = e.user(30_000 * USDC);
    let alice = e.user(1_000 * USDC);
    let whale = e.user(10_000 * USDC);
    let liq = e.user(1 * USDC);
    let m = e.create_market(&lp, 500_000, 30 * DAY, 2 * DAY, 20_000 * USDC, 5_000 * USDC);
    let eq0 = e.market(&m).equity();
    e.open(&m, &alice, SIDE_YES, 1_000 * USDC, 110 * USDC).unwrap();
    // News: the whale dumps the odds by buying NO.
    e.buy(&m, &whale, SIDE_NO, 8_000 * USDC).unwrap();
    assert!(e.liquidate(&m, &liq, &alice.pubkey(), SIDE_YES).is_err(), "mark has not moved yet");
    let mut liquidated = false;
    for _ in 0..20 {
        e.advance(120);
        e.poke(&m, &liq);
        if e.liquidate(&m, &liq, &alice.pubkey(), SIDE_YES).is_ok() {
            liquidated = true;
            break;
        }
    }
    assert!(liquidated);
    let mk = e.market(&m);
    assert_eq!((mk.long_oi, mk.hedge), (0, 0));
    // The position is closed at the actual hedge-unwind price (the dumped spot), not the lagging
    // mark. A gap bigger than the margin (here a dump of 40% of pool depth) becomes recorded bad debt:
    // the vault never loses more than that.
    let eq1 = mk.equity();
    println!("vault equity change: {}, recorded bad debt: {}", eq1 - eq0, mk.bad_debt);
    assert!(mk.bad_debt > 0);
    assert!(eq0 - eq1 <= mk.bad_debt as i128 + LIQ_MIN_REWARD as i128, "vault lost more than the gap + keeper fee");
    assert!(e.svm.get_account(&e.pos_pda(&m, &alice.pubkey(), SIDE_YES)).map(|a| a.data.is_empty()).unwrap_or(true));
    assert!(e.balance(&e.ata(&liq.pubkey())) > 1 * USDC);
    e.check_invariants(&m);
}

#[test]
fn resolution_settles_perps_spot_and_lp() {
    let mut e = Env::new();
    let lp = e.user(30_000 * USDC);
    let alice = e.user(1_000 * USDC);
    let bob = e.user(1_000 * USDC);
    let m = e.create_market(&lp, 400_000, 3 * DAY, DAY, 20_000 * USDC, 5_000 * USDC);
    e.open(&m, &alice, SIDE_YES, 500 * USDC, 500 * USDC).unwrap(); // fully collateralised long
    e.buy(&m, &bob, SIDE_YES, 100 * USDC).unwrap();
    let entry = e.get::<Position>(&e.pos_pda(&m, &alice.pubkey(), SIDE_YES)).entry;
    assert!(e.resolve(&m, &lp, SIDE_YES).unwrap_err().contains("TooEarly"));
    assert!(e.resolve(&m, &alice, SIDE_YES).is_err(), "only the resolver");
    e.advance(3 * DAY);
    e.resolve(&m, &lp, SIDE_YES).unwrap();
    e.check_invariants(&m);

    // Alice settles: collateral + size * (1 - entry) - funding (none: no skew time... some)
    let owed = e.market(&m).funding_owed(&e.get::<Position>(&e.pos_pda(&m, &alice.pubkey(), SIDE_YES)));
    assert!(owed > 0, "the unhedged-by-shorts long paid funding to LPs");
    let before = e.balance(&e.ata(&alice.pubkey()));
    let i = e.ix(ix::SettlePosition {}.data(), e.manage_accs(&m, &alice, SIDE_YES));
    e.send(&[i], &[&alice]).unwrap();
    let got = e.balance(&e.ata(&alice.pubkey())) - before;
    let expected = 500 * USDC + 500 * (1_000_000 - entry) - owed;
    assert!(got.abs_diff(expected) <= 2, "settle {got} vs {expected}");

    // Bob redeems his YES shares 1:1.
    let h: Holding = e.get(&e.holding_pda(&m, &bob.pubkey()));
    let before = e.balance(&e.ata(&bob.pubkey()));
    let i = e.ix(ix::Redeem {}.data(), acc::Redeem {
        user: bob.pubkey(), market: m, vault: e.vault_pda(&m), user_usdc: e.ata(&bob.pubkey()),
        holding: e.holding_pda(&m, &bob.pubkey()), token_program: tok(),
    }.to_account_metas(None));
    e.send(&[i], &[&bob]).unwrap();
    assert_eq!(e.balance(&e.ata(&bob.pubkey())) - before, h.yes);
    e.check_invariants(&m);

    // The perp vault was the counterparty to a winning 500-share long. Unhedged that would cost
    // ~500*(1-entry) ~= 290 USDC; self-hedged, the vault ends up positive (funding + fees).
    let pnl = vault_pnl(&e, &m);
    println!("perp vault PnL after a winning long: {pnl}");
    assert!(pnl > 0, "vault pnl {pnl}");

    // LP and pool owner withdraw everything; the market vault is left with dust only.
    withdraw_all(&mut e, &m, &lp);
    assert!(e.balance(&e.vault_pda(&m)) <= 2, "dust only");
}

fn withdraw_all(e: &mut Env, m: &Pubkey, lp: &Keypair) -> u64 {
    let shares = e.get::<LpPosition>(&e.lp_pda(m, &lp.pubkey())).shares;
    let i = e.ix(ix::WithdrawLp { shares }.data(), acc::Lp {
        user: lp.pubkey(), market: *m, vault: e.vault_pda(m), user_usdc: e.ata(&lp.pubkey()),
        lp_position: e.lp_pda(m, &lp.pubkey()), token_program: tok(), system_program: sys(),
    }.to_account_metas(None));
    e.send(&[i], &[lp]).unwrap();
    let i = e.ix(ix::ClaimPool {}.data(), acc::ClaimPool {
        creator: lp.pubkey(), market: *m, vault: e.vault_pda(m), creator_usdc: e.ata(&lp.pubkey()),
        token_program: tok(),
    }.to_account_metas(None));
    e.send(&[i], &[lp]).unwrap();
    e.balance(&e.ata(&lp.pubkey()))
}

fn vault_pnl(e: &Env, m: &Pubkey) -> i128 {
    let mk = e.market(m);
    mk.lp_cash as i128 - 5_000 * USDC as i128
}

#[test]
fn lp_deposit_and_withdraw_at_fair_share() {
    let mut e = Env::new();
    let lp = e.user(30_000 * USDC);
    let lp2 = e.user(1_000 * USDC);
    let m = e.create_market(&lp, 500_000, 10 * DAY, 2 * DAY, 20_000 * USDC, 5_000 * USDC);
    let accs = |e: &Env, u: &Keypair| acc::Lp {
        user: u.pubkey(), market: m, vault: e.vault_pda(&m), user_usdc: e.ata(&u.pubkey()),
        lp_position: e.lp_pda(&m, &u.pubkey()), token_program: tok(), system_program: sys(),
    }.to_account_metas(None);
    let i = e.ix(ix::DepositLp { amount: 1_000 * USDC }.data(), accs(&e, &lp2));
    e.send(&[i], &[&lp2]).unwrap();
    let s = e.get::<LpPosition>(&e.lp_pda(&m, &lp2.pubkey())).shares;
    assert!((s as i64 - 1_000 * USDC as i64).abs() < 10);
    e.check_invariants(&m);
    let i = e.ix(ix::WithdrawLp { shares: s }.data(), accs(&e, &lp2));
    e.send(&[i], &[&lp2]).unwrap();
    let b = e.balance(&e.ata(&lp2.pubkey()));
    assert!(b <= 1_000 * USDC && b + 10 >= 1_000 * USDC);
    e.check_invariants(&m);
}

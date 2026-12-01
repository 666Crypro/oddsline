use anchor_lang::prelude::*;

use crate::{constants::*, error::OddsError, math::*};

#[account]
#[derive(InitSpace)]
pub struct Config {
    pub admin: Pubkey,
    pub usdc_mint: Pubkey,
    pub fee_bps: u16,
    pub market_count: u64,
    pub bump: u8,
    pub mint_bump: u8,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default, InitSpace)]
pub struct PricePoint {
    pub ts: i64,
    pub mark: u32,
    pub spot: u32,
}

pub const STATUS_OPEN: u8 = 0;
pub const STATUS_RESOLVED: u8 = 1;
pub const SIDE_YES: u8 = 0;
pub const SIDE_NO: u8 = 1;

#[account]
#[derive(InitSpace)]
pub struct Market {
    pub id: u64,
    pub creator: Pubkey,
    pub resolver: Pubkey,
    #[max_len(MAX_QUESTION_LEN)]
    pub question: String,
    pub created_ts: i64,
    pub close_ts: i64,
    /// Seconds before close over which leverage decays from 5x to 1x.
    pub hazard_window: i64,
    pub status: u8,
    pub outcome: u8,
    pub fee_bps: u16,
    // FPMM (complete-set pool)
    pub pool_yes: u64,
    pub pool_no: u64,
    /// Pool-owner inventory parked at creation to set the initial odds (belongs to the creator).
    pub inv_yes: u64,
    pub inv_no: u64,
    /// Spot fees owed to the pool owner, and the pool owner's claim after resolution.
    pub pool_fees: u64,
    pub creator_claim: u64,
    // Shares held by users (spot) and by the perp vault (hedge only)
    pub holders_yes: u64,
    pub holders_no: u64,
    pub vault_yes: u64,
    pub vault_no: u64,
    /// Net hedge currently held for perp skew (+ YES / - NO) == vault_yes - vault_no.
    pub hedge: i64,
    // Perp LP vault (separate from the spot pool, so hedging really moves risk out of it)
    pub lp_cash: u64,
    pub lp_shares: u64,
    pub fees_collected: u64,
    pub bad_debt: u64,
    // Perps
    pub trader_collateral: u64,
    pub long_oi: u64,
    pub short_oi: u64,
    pub long_entry_value: u64,
    pub short_entry_value: u64,
    pub cum_funding_long: u128,
    pub cum_funding_short: u128,
    pub last_funding_ts: i64,
    // Oracle
    pub mark: u64,
    pub last_mark_ts: i64,
    pub history_head: u8,
    pub history: [PricePoint; HISTORY_LEN],
    pub bump: u8,
    pub vault_bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct Holding {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub yes: u64,
    pub no: u64,
    pub bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct LpPosition {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub shares: u64,
    pub bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct Position {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub side: u8,
    pub size: u64,
    pub entry: u64,
    pub collateral: u64,
    pub funding_snapshot: u128,
    pub opened_ts: i64,
    pub bump: u8,
}

/// What the vault traded in the pool to re-hedge, used to price perp fills.
#[derive(Default, Clone, Copy, Debug)]
pub struct HedgeFill {
    pub yes_bought: u64,
    pub yes_cost: u64,
    pub yes_sold: u64,
    pub yes_proceeds: u64,
    pub no_bought: u64,
    pub no_cost: u64,
    pub no_sold: u64,
    pub no_proceeds: u64,
}

impl HedgeFill {
    /// Average YES-probability price paid when net exposure went *up* by `size`
    /// (buying YES at cost, or selling NO: each NO sold at b is a YES bought at 1-b).
    pub fn buy_price(&self, size: u64) -> u64 {
        let v = self.yes_cost as u128 + self.no_sold as u128 - self.no_proceeds as u128;
        (v * PPM).div_ceil(size.max(1) as u128) as u64
    }
    /// Average YES-probability price received when net exposure went *down* by `size`.
    pub fn sell_price(&self, size: u64) -> u64 {
        let v = (self.yes_proceeds as u128 + self.no_bought as u128).saturating_sub(self.no_cost as u128);
        (v * PPM / size.max(1) as u128) as u64
    }
}

impl Market {
    pub fn is_open(&self, now: i64) -> bool {
        self.status == STATUS_OPEN && now < self.close_ts
    }

    pub fn spot(&self) -> u64 {
        spot_price_yes(self.pool_yes, self.pool_no)
    }

    /// Move the mark toward spot (using the spot *before* the current trade) and accrue funding.
    pub fn update(&mut self, now: i64) {
        if self.status != STATUS_OPEN {
            return;
        }
        let spot = self.spot();
        let dt = now - self.last_mark_ts;
        if dt > 0 {
            self.mark = ema_step(self.mark, spot, dt, EMA_TAU, MAX_MARK_MOVE);
            self.last_mark_ts = now;
            self.push_history(now, spot);
        }
        self.accrue_funding(now);
    }

    pub fn push_history(&mut self, now: i64, spot: u64) {
        let last = self.history[(self.history_head as usize + HISTORY_LEN - 1) % HISTORY_LEN];
        // one point per 30s keeps the 48-slot ring useful for a chart
        if last.ts != 0 && now - last.ts < 30 {
            let i = (self.history_head as usize + HISTORY_LEN - 1) % HISTORY_LEN;
            self.history[i] = PricePoint { ts: now, mark: self.mark as u32, spot: spot as u32 };
            return;
        }
        let i = self.history_head as usize % HISTORY_LEN;
        self.history[i] = PricePoint { ts: now, mark: self.mark as u32, spot: spot as u32 };
        self.history_head = ((i + 1) % HISTORY_LEN) as u8;
    }

    /// The majority side pays funding into the vault: rate = K * |L-S|/(L+S) per hour.
    pub fn accrue_funding(&mut self, now: i64) {
        let dt = now - self.last_funding_ts;
        if dt <= 0 {
            return;
        }
        self.last_funding_ts = now;
        let l = self.long_oi as u128;
        let s = self.short_oi as u128;
        if l + s == 0 || l == s {
            return;
        }
        let skew = l.abs_diff(s);
        // index in ppm * 1e6 per share
        let inc = FUNDING_PPM_PER_HOUR * PPM * skew / (l + s) * dt as u128 / 3600;
        if l > s {
            self.cum_funding_long += inc;
        } else {
            self.cum_funding_short += inc;
        }
    }

    pub fn funding_index(&self, side: u8) -> u128 {
        if side == SIDE_YES { self.cum_funding_long } else { self.cum_funding_short }
    }

    pub fn funding_owed(&self, p: &Position) -> u64 {
        let d = self.funding_index(p.side).saturating_sub(p.funding_snapshot);
        (p.size as u128 * d / (PPM * PPM)) as u64
    }

    /// Unrealized trader PnL (sum over all positions) at `price`.
    pub fn traders_pnl(&self, price: u64) -> i128 {
        let lv = value_at(self.long_oi, price) as i128;
        let sv = value_at(self.short_oi, price) as i128;
        (lv - self.long_entry_value as i128) + (self.short_entry_value as i128 - sv)
    }

    /// Perp LP vault equity, marked at `mark`: cash + hedge shares - traders' unrealized PnL.
    pub fn equity(&self) -> i128 {
        let p = self.mark;
        let q = PPM as u64 - p;
        let assets = self.lp_cash as u128 + value_at(self.vault_yes, p) + value_at(self.vault_no, q);
        assets as i128 - self.traders_pnl(p)
    }

    pub fn oi_risk(&self) -> u128 {
        jump_risk(true, self.long_oi, self.mark) as u128
            + jump_risk(false, self.short_oi, self.mark) as u128
    }

    // ---- pool operations (all keep the vault-token invariant) ----

    /// Spend `amount` collateral (already in the vault) to buy shares of `side` from the pool.
    pub fn pool_buy(&mut self, side: u8, amount: u64) -> Result<u64> {
        let (r_in, r_other) = self.reserves(side);
        let (out, a, b) = fpmm_buy(r_in, r_other, amount).ok_or(OddsError::Math)?;
        self.set_reserves(side, a, b);
        Ok(out)
    }

    pub fn pool_buy_exact(&mut self, side: u8, shares: u64) -> Result<u64> {
        let (r_in, r_other) = self.reserves(side);
        let (cost, a, b) = fpmm_buy_exact(r_in, r_other, shares).ok_or(OddsError::InsufficientLiquidity)?;
        self.set_reserves(side, a, b);
        Ok(cost)
    }

    pub fn pool_sell(&mut self, side: u8, shares: u64) -> Result<u64> {
        let (r_in, r_other) = self.reserves(side);
        let (out, a, b) = fpmm_sell(r_in, r_other, shares).ok_or(OddsError::InsufficientLiquidity)?;
        self.set_reserves(side, a, b);
        Ok(out)
    }

    fn reserves(&self, side: u8) -> (u64, u64) {
        if side == SIDE_YES { (self.pool_yes, self.pool_no) } else { (self.pool_no, self.pool_yes) }
    }

    fn set_reserves(&mut self, side: u8, r_in: u64, r_other: u64) {
        if side == SIDE_YES {
            self.pool_yes = r_in;
            self.pool_no = r_other;
        } else {
            self.pool_no = r_in;
            self.pool_yes = r_other;
        }
    }

    /// Self-hedging: make the vault hold exactly the net perp skew as outcome shares
    /// (+N YES when longs exceed shorts by N, N NO in the opposite case). Paid from lp_cash.
    pub fn rebalance_hedge(&mut self) -> Result<HedgeFill> {
        let mut f = HedgeFill::default();
        let target = self.long_oi as i128 - self.short_oi as i128;
        let cur = self.hedge as i128;
        if target == cur {
            return Ok(f);
        }
        // 1) reduce the side we no longer need
        if cur > 0 && target < cur {
            let sell = (cur - target.max(0)) as u64;
            let got = self.pool_sell(SIDE_YES, sell)?;
            self.vault_yes -= sell;
            self.lp_cash += got;
            f.yes_sold = sell;
            f.yes_proceeds = got;
        } else if cur < 0 && target > cur {
            let sell = (target.min(0) - cur) as u64;
            let got = self.pool_sell(SIDE_NO, sell)?;
            self.vault_no -= sell;
            self.lp_cash += got;
            f.no_sold = sell;
            f.no_proceeds = got;
        }
        // 2) add to the side we need
        if target > 0 && target > cur.max(0) {
            let buy = (target - cur.max(0)) as u64;
            let cost = self.pool_buy_exact(SIDE_YES, buy)?;
            self.lp_cash = self.lp_cash.checked_sub(cost).ok_or(OddsError::InsufficientLiquidity)?;
            self.vault_yes += buy;
            f.yes_bought = buy;
            f.yes_cost = cost;
        } else if target < 0 && target < cur.min(0) {
            let buy = (cur.min(0) - target) as u64;
            let cost = self.pool_buy_exact(SIDE_NO, buy)?;
            self.lp_cash = self.lp_cash.checked_sub(cost).ok_or(OddsError::InsufficientLiquidity)?;
            self.vault_no += buy;
            f.no_bought = buy;
            f.no_cost = cost;
        }
        self.hedge = target as i64;
        Ok(f)
    }

    /// After resolution: the vault's winning hedge shares become vault cash; the pool's and the
    /// inventory's winning shares plus spot fees become the creator's claim.
    pub fn settle_vault(&mut self) {
        let (vault_win, pool_win) = if self.outcome == SIDE_YES {
            (self.vault_yes, self.pool_yes + self.inv_yes)
        } else {
            (self.vault_no, self.pool_no + self.inv_no)
        };
        self.lp_cash += vault_win;
        self.creator_claim = pool_win + self.pool_fees;
        self.pool_fees = 0;
        self.inv_yes = 0;
        self.inv_no = 0;
        self.pool_yes = 0;
        self.pool_no = 0;
        self.vault_yes = 0;
        self.vault_no = 0;
        self.hedge = 0;
    }

    /// Token balance the market vault must hold (checked by tests).
    pub fn required_balance(&self) -> u64 {
        if self.status == STATUS_RESOLVED {
            let h = if self.outcome == SIDE_YES { self.holders_yes } else { self.holders_no };
            h + self.lp_cash + self.trader_collateral + self.creator_claim
        } else {
            self.pool_yes + self.inv_yes + self.vault_yes + self.holders_yes
                + self.lp_cash + self.trader_collateral + self.pool_fees
        }
    }
}

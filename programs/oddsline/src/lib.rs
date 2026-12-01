//! Oddsline: leveraged perpetuals on prediction-market odds, with a self-hedging LP vault,
//! resolution-aware ("jump") margin and a fully on-chain mark (clamped EMA of the in-program FPMM).
pub mod constants;
pub mod error;
pub mod instructions;
pub mod math;
pub mod state;

use anchor_lang::prelude::*;

pub use constants::*;
pub use instructions::*;
pub use state::*;

declare_id!("DLWcSx1kvZrFyqhyHPSmB1rb2Bpbhyy3SFLMEU6hy8kL");

#[program]
pub mod oddsline {
    use super::*;

    pub fn init_config(ctx: Context<InitConfig>, fee_bps: u16) -> Result<()> {
        instructions::handle_init_config(ctx, fee_bps)
    }

    pub fn faucet(ctx: Context<Faucet>, amount: u64) -> Result<()> {
        instructions::handle_faucet(ctx, amount)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_market(
        ctx: Context<CreateMarket>,
        question: String,
        close_ts: i64,
        hazard_window: i64,
        initial_prob: u64,
        seed_pool: u64,
        seed_cash: u64,
    ) -> Result<()> {
        instructions::handle_create_market(ctx, question, close_ts, hazard_window, initial_prob, seed_pool, seed_cash)
    }

    pub fn poke(ctx: Context<Poke>) -> Result<()> {
        instructions::handle_poke(ctx)
    }

    pub fn buy(ctx: Context<Trade>, side: u8, amount: u64, min_out: u64) -> Result<()> {
        instructions::handle_buy(ctx, side, amount, min_out)
    }

    pub fn sell(ctx: Context<Trade>, side: u8, shares: u64, min_out: u64) -> Result<()> {
        instructions::handle_sell(ctx, side, shares, min_out)
    }

    pub fn deposit_lp(ctx: Context<Lp>, amount: u64) -> Result<()> {
        instructions::handle_deposit_lp(ctx, amount)
    }

    pub fn withdraw_lp(ctx: Context<Lp>, shares: u64) -> Result<()> {
        instructions::handle_withdraw_lp(ctx, shares)
    }

    pub fn open_position(
        ctx: Context<OpenPosition>,
        side: u8,
        size: u64,
        collateral: u64,
        limit_price: u64,
    ) -> Result<()> {
        instructions::handle_open_position(ctx, side, size, collateral, limit_price)
    }

    pub fn add_collateral(ctx: Context<ManagePosition>, amount: u64) -> Result<()> {
        instructions::handle_add_collateral(ctx, amount)
    }

    pub fn close_position(ctx: Context<ManagePosition>, limit_price: u64) -> Result<()> {
        instructions::handle_close_position(ctx, limit_price)
    }

    pub fn liquidate(ctx: Context<Liquidate>) -> Result<()> {
        instructions::handle_liquidate(ctx)
    }

    pub fn resolve(ctx: Context<Resolve>, outcome: u8) -> Result<()> {
        instructions::handle_resolve(ctx, outcome)
    }

    pub fn settle_position(ctx: Context<ManagePosition>) -> Result<()> {
        instructions::handle_settle_position(ctx)
    }

    pub fn redeem(ctx: Context<Redeem>) -> Result<()> {
        instructions::handle_redeem(ctx)
    }

    pub fn claim_pool(ctx: Context<ClaimPool>) -> Result<()> {
        instructions::handle_claim_pool(ctx)
    }
}

use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token::{self, Mint, MintTo, Token, TokenAccount, Transfer},
};

use crate::{constants::*, error::OddsError, math::*, state::*};

// ---------------------------------------------------------------- helpers

fn pull<'info>(
    token_program: &Program<'info, Token>,
    from: &Account<'info, TokenAccount>,
    to: &Account<'info, TokenAccount>,
    authority: &Signer<'info>,
    amount: u64,
) -> Result<()> {
    if amount == 0 {
        return Ok(());
    }
    token::transfer(
        CpiContext::new(
            token_program.key(),
            Transfer {
                from: from.to_account_info(),
                to: to.to_account_info(),
                authority: authority.to_account_info(),
            },
        ),
        amount,
    )
}

fn push<'info>(
    token_program: &Program<'info, Token>,
    vault: &Account<'info, TokenAccount>,
    to: &Account<'info, TokenAccount>,
    market: &Account<'info, Market>,
    amount: u64,
) -> Result<()> {
    if amount == 0 {
        return Ok(());
    }
    let id = market.id.to_le_bytes();
    let seeds: &[&[u8]] = &[MARKET_SEED, &id, &[market.bump]];
    token::transfer(
        CpiContext::new_with_signer(
            token_program.key(),
            Transfer {
                from: vault.to_account_info(),
                to: to.to_account_info(),
                authority: market.to_account_info(),
            },
            &[seeds],
        ),
        amount,
    )
}

fn now() -> Result<i64> {
    Ok(Clock::get()?.unix_timestamp)
}

fn check_side(side: u8) -> Result<()> {
    require!(side == SIDE_YES || side == SIDE_NO, OddsError::InvalidParam);
    Ok(())
}

#[event]
pub struct TradeEvent {
    pub market: Pubkey,
    pub user: Pubkey,
    pub kind: u8, // 0 buy, 1 sell, 2 open, 3 close, 4 liquidate, 5 settle
    pub side: u8,
    pub size: u64,
    pub price: u64,
    pub mark: u64,
    pub spot: u64,
    pub ts: i64,
}

fn emit_trade(m: &Market, key: Pubkey, user: Pubkey, kind: u8, side: u8, size: u64, price: u64, ts: i64) {
    emit!(TradeEvent { market: key, user, kind, side, size, price, mark: m.mark, spot: m.spot(), ts });
}

// ---------------------------------------------------------------- config + faucet

#[derive(Accounts)]
pub struct InitConfig<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(init, payer = admin, space = 8 + Config::INIT_SPACE, seeds = [CONFIG_SEED], bump)]
    pub config: Account<'info, Config>,
    #[account(
        init, payer = admin, seeds = [USDC_SEED], bump,
        mint::decimals = USDC_DECIMALS, mint::authority = config,
    )]
    pub usdc_mint: Account<'info, Mint>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

pub fn handle_init_config(ctx: Context<InitConfig>, fee_bps: u16) -> Result<()> {
    require!(fee_bps <= 200, OddsError::InvalidParam);
    let c = &mut ctx.accounts.config;
    c.admin = ctx.accounts.admin.key();
    c.usdc_mint = ctx.accounts.usdc_mint.key();
    c.fee_bps = fee_bps;
    c.market_count = 0;
    c.bump = ctx.bumps.config;
    c.mint_bump = ctx.bumps.usdc_mint;
    Ok(())
}

#[derive(Accounts)]
pub struct Faucet<'info> {
    #[account(mut)]
    pub user: Signer<'info>,
    #[account(seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Account<'info, Config>,
    #[account(mut, address = config.usdc_mint)]
    pub usdc_mint: Account<'info, Mint>,
    #[account(
        init_if_needed, payer = user,
        associated_token::mint = usdc_mint, associated_token::authority = user,
    )]
    pub user_usdc: Account<'info, TokenAccount>,
    pub token_program: Program<'info, Token>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}

/// Mints demo (valueless, devnet-only) mock USDC to the caller.
pub fn handle_faucet(ctx: Context<Faucet>, amount: u64) -> Result<()> {
    require!(amount > 0 && amount <= FAUCET_MAX, OddsError::InvalidParam);
    let seeds: &[&[u8]] = &[CONFIG_SEED, &[ctx.accounts.config.bump]];
    token::mint_to(
        CpiContext::new_with_signer(
            ctx.accounts.token_program.key(),
            MintTo {
                mint: ctx.accounts.usdc_mint.to_account_info(),
                to: ctx.accounts.user_usdc.to_account_info(),
                authority: ctx.accounts.config.to_account_info(),
            },
            &[seeds],
        ),
        amount,
    )
}

// ---------------------------------------------------------------- markets

#[derive(Accounts)]
pub struct CreateMarket<'info> {
    #[account(mut)]
    pub creator: Signer<'info>,
    #[account(mut, seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Account<'info, Config>,
    #[account(
        init, payer = creator, space = 8 + Market::INIT_SPACE,
        seeds = [MARKET_SEED, &config.market_count.to_le_bytes()], bump,
    )]
    pub market: Box<Account<'info, Market>>,
    #[account(
        init, payer = creator, seeds = [VAULT_SEED, market.key().as_ref()], bump,
        token::mint = usdc_mint, token::authority = market,
    )]
    pub vault: Box<Account<'info, TokenAccount>>,
    #[account(address = config.usdc_mint)]
    pub usdc_mint: Box<Account<'info, Mint>>,
    #[account(mut, token::mint = usdc_mint, token::authority = creator)]
    pub creator_usdc: Box<Account<'info, TokenAccount>>,
    #[account(
        init, payer = creator, space = 8 + LpPosition::INIT_SPACE,
        seeds = [LP_SEED, market.key().as_ref(), creator.key().as_ref()], bump,
    )]
    pub lp_position: Box<Account<'info, LpPosition>>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

pub fn handle_create_market(
    ctx: Context<CreateMarket>,
    question: String,
    close_ts: i64,
    hazard_window: i64,
    initial_prob: u64,
    seed_pool: u64,
    seed_cash: u64,
) -> Result<()> {
    let t = now()?;
    require!(question.len() <= MAX_QUESTION_LEN && !question.is_empty(), OddsError::InvalidParam);
    require!(close_ts > t && hazard_window >= 0, OddsError::InvalidParam);
    require!((20_000..=980_000).contains(&initial_prob), OddsError::InvalidParam);
    require!(seed_pool >= MIN_SEED, OddsError::InvalidParam);

    let fee_bps = ctx.accounts.config.fee_bps;
    let id = ctx.accounts.config.market_count;
    ctx.accounts.config.market_count += 1;

    let m = &mut ctx.accounts.market;
    m.id = id;
    m.creator = ctx.accounts.creator.key();
    m.resolver = ctx.accounts.creator.key();
    m.question = question;
    m.created_ts = t;
    m.close_ts = close_ts;
    m.hazard_window = hazard_window;
    m.status = STATUS_OPEN;
    m.fee_bps = fee_bps;
    // Mint `seed_pool` complete sets, keep the pool at the initial probability and park the
    // excess side as vault inventory.
    let p = initial_prob as u128;
    let s = seed_pool as u128;
    if initial_prob >= 500_000 {
        m.pool_no = seed_pool;
        m.pool_yes = (s * (PPM - p) / p) as u64;
        m.inv_yes = seed_pool - m.pool_yes;
    } else {
        m.pool_yes = seed_pool;
        m.pool_no = (s * p / (PPM - p)) as u64;
        m.inv_no = seed_pool - m.pool_no;
    }
    m.lp_cash = seed_cash;
    m.lp_shares = seed_cash;
    m.mark = m.spot();
    m.last_mark_ts = t;
    m.last_funding_ts = t;
    m.bump = ctx.bumps.market;
    m.vault_bump = ctx.bumps.vault;
    let spot = m.spot();
    m.push_history(t, spot);

    let lp = &mut ctx.accounts.lp_position;
    lp.market = m.key();
    lp.owner = ctx.accounts.creator.key();
    lp.shares = seed_cash;
    lp.bump = ctx.bumps.lp_position;

    pull(
        &ctx.accounts.token_program,
        &ctx.accounts.creator_usdc,
        &ctx.accounts.vault,
        &ctx.accounts.creator,
        seed_pool + seed_cash,
    )
}

#[derive(Accounts)]
pub struct Poke<'info> {
    #[account(mut)]
    pub market: Account<'info, Market>,
}

pub fn handle_poke(ctx: Context<Poke>) -> Result<()> {
    let t = now()?;
    ctx.accounts.market.update(t);
    Ok(())
}

// ---------------------------------------------------------------- spot

#[derive(Accounts)]
pub struct Trade<'info> {
    #[account(mut)]
    pub user: Signer<'info>,
    #[account(mut)]
    pub market: Box<Account<'info, Market>>,
    #[account(mut, seeds = [VAULT_SEED, market.key().as_ref()], bump = market.vault_bump)]
    pub vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = vault.mint, token::authority = user)]
    pub user_usdc: Box<Account<'info, TokenAccount>>,
    #[account(
        init_if_needed, payer = user, space = 8 + Holding::INIT_SPACE,
        seeds = [HOLDING_SEED, market.key().as_ref(), user.key().as_ref()], bump,
    )]
    pub holding: Box<Account<'info, Holding>>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

pub fn handle_buy(ctx: Context<Trade>, side: u8, amount: u64, min_out: u64) -> Result<()> {
    check_side(side)?;
    let t = now()?;
    let key = ctx.accounts.market.key();
    let m = &mut ctx.accounts.market;
    require!(m.is_open(t), OddsError::MarketClosed);
    require!(amount > 0, OddsError::InvalidParam);
    m.update(t);
    let fee = (amount as u128 * m.fee_bps as u128 / BPS) as u64;
    let out = m.pool_buy(side, amount - fee)?;
    require!(out >= min_out, OddsError::Slippage);
    m.pool_fees += fee;
    m.fees_collected += fee;
    let h = &mut ctx.accounts.holding;
    h.market = key;
    h.owner = ctx.accounts.user.key();
    h.bump = ctx.bumps.holding;
    if side == SIDE_YES {
        m.holders_yes += out;
        h.yes += out;
    } else {
        m.holders_no += out;
        h.no += out;
    }
    let price = (amount as u128 * PPM / out.max(1) as u128) as u64;
    emit_trade(m, key, h.owner, 0, side, out, price, t);
    pull(&ctx.accounts.token_program, &ctx.accounts.user_usdc, &ctx.accounts.vault, &ctx.accounts.user, amount)
}

pub fn handle_sell(ctx: Context<Trade>, side: u8, shares: u64, min_out: u64) -> Result<()> {
    check_side(side)?;
    let t = now()?;
    let key = ctx.accounts.market.key();
    let m = &mut ctx.accounts.market;
    require!(m.is_open(t), OddsError::MarketClosed);
    require!(shares > 0, OddsError::InvalidParam);
    m.update(t);
    let h = &mut ctx.accounts.holding;
    if side == SIDE_YES {
        require!(h.yes >= shares, OddsError::NotEnoughShares);
        h.yes -= shares;
        m.holders_yes -= shares;
    } else {
        require!(h.no >= shares, OddsError::NotEnoughShares);
        h.no -= shares;
        m.holders_no -= shares;
    }
    let got = m.pool_sell(side, shares)?;
    let fee = (got as u128 * m.fee_bps as u128 / BPS) as u64;
    let pay = got - fee;
    require!(pay >= min_out, OddsError::Slippage);
    m.pool_fees += fee;
    m.fees_collected += fee;
    let price = (pay as u128 * PPM / shares as u128) as u64;
    emit_trade(m, key, h.owner, 1, side, shares, price, t);
    let m = &ctx.accounts.market;
    push(&ctx.accounts.token_program, &ctx.accounts.vault, &ctx.accounts.user_usdc, m, pay)
}

// ---------------------------------------------------------------- LP vault

#[derive(Accounts)]
pub struct Lp<'info> {
    #[account(mut)]
    pub user: Signer<'info>,
    #[account(mut)]
    pub market: Box<Account<'info, Market>>,
    #[account(mut, seeds = [VAULT_SEED, market.key().as_ref()], bump = market.vault_bump)]
    pub vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = vault.mint, token::authority = user)]
    pub user_usdc: Box<Account<'info, TokenAccount>>,
    #[account(
        init_if_needed, payer = user, space = 8 + LpPosition::INIT_SPACE,
        seeds = [LP_SEED, market.key().as_ref(), user.key().as_ref()], bump,
    )]
    pub lp_position: Box<Account<'info, LpPosition>>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

pub fn handle_deposit_lp(ctx: Context<Lp>, amount: u64) -> Result<()> {
    let t = now()?;
    let key = ctx.accounts.market.key();
    let m = &mut ctx.accounts.market;
    require!(m.status == STATUS_OPEN, OddsError::MarketClosed);
    require!(amount > 0, OddsError::InvalidParam);
    m.update(t);
    let e = m.equity();
    let shares = if m.lp_shares == 0 {
        amount
    } else {
        require!(e > 0, OddsError::InsufficientLiquidity);
        (amount as u128 * m.lp_shares as u128 / e as u128) as u64
    };
    require!(shares > 0, OddsError::InvalidParam);
    m.lp_shares += shares;
    m.lp_cash += amount;
    let lp = &mut ctx.accounts.lp_position;
    lp.market = key;
    lp.owner = ctx.accounts.user.key();
    lp.bump = ctx.bumps.lp_position;
    lp.shares += shares;
    pull(&ctx.accounts.token_program, &ctx.accounts.user_usdc, &ctx.accounts.vault, &ctx.accounts.user, amount)
}

pub fn handle_withdraw_lp(ctx: Context<Lp>, shares: u64) -> Result<()> {
    let t = now()?;
    let m = &mut ctx.accounts.market;
    let lp = &mut ctx.accounts.lp_position;
    require!(shares > 0 && lp.shares >= shares, OddsError::NotEnoughShares);
    m.update(t);
    let e = m.equity();
    require!(e > 0, OddsError::InsufficientLiquidity);
    let amount = (shares as u128 * e as u128 / m.lp_shares as u128) as u64;
    require!(m.lp_cash >= amount, OddsError::InsufficientLiquidity);
    m.lp_cash -= amount;
    m.lp_shares -= shares;
    lp.shares -= shares;
    if m.status == STATUS_OPEN {
        let e2 = m.equity().max(0) as u128;
        require!(m.oi_risk() <= OI_CAP_X * e2, OddsError::OiCap);
    }
    let m = &ctx.accounts.market;
    push(&ctx.accounts.token_program, &ctx.accounts.vault, &ctx.accounts.user_usdc, m, amount)
}

// ---------------------------------------------------------------- perps on odds

#[derive(Accounts)]
#[instruction(side: u8)]
pub struct OpenPosition<'info> {
    #[account(mut)]
    pub user: Signer<'info>,
    #[account(mut)]
    pub market: Box<Account<'info, Market>>,
    #[account(mut, seeds = [VAULT_SEED, market.key().as_ref()], bump = market.vault_bump)]
    pub vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = vault.mint, token::authority = user)]
    pub user_usdc: Box<Account<'info, TokenAccount>>,
    #[account(
        init, payer = user, space = 8 + Position::INIT_SPACE,
        seeds = [POSITION_SEED, market.key().as_ref(), user.key().as_ref(), &[side]], bump,
    )]
    pub position: Box<Account<'info, Position>>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

/// Open a perp on the YES probability. side 0 = long, 1 = short. `size` is in shares
/// (one share moves 1 USDC between 0 and 1). `limit_price` caps the fill (long) or floors it (short).
pub fn handle_open_position(
    ctx: Context<OpenPosition>,
    side: u8,
    size: u64,
    collateral: u64,
    limit_price: u64,
) -> Result<()> {
    check_side(side)?;
    let t = now()?;
    let key = ctx.accounts.market.key();
    let m = &mut ctx.accounts.market;
    require!(m.is_open(t), OddsError::MarketClosed);
    require!(size >= 1_000 && collateral > 0, OddsError::InvalidParam);
    m.update(t);
    let is_long = side == SIDE_YES;
    if is_long { m.long_oi += size } else { m.short_oi += size }
    let fill = m.rebalance_hedge()?;
    // Fill at the worse of the mark and the hedge's average execution price, so the trader
    // (not the LPs) pays the price impact of hedging their own position.
    let entry = if is_long {
        m.mark.max(fill.buy_price(size)).min(PPM as u64)
    } else {
        m.mark.min(fill.sell_price(size))
    };
    if is_long {
        require!(entry <= limit_price, OddsError::Slippage);
    } else {
        require!(entry >= limit_price, OddsError::Slippage);
    }
    let risk = jump_risk(is_long, size, entry);
    let (im, _) = margin_bps(hazard_bps(t, m.close_ts, m.hazard_window));
    require!(collateral as u128 * BPS >= risk as u128 * im as u128, OddsError::InsufficientMargin);
    let ev = value_at(size, entry) as u64;
    if is_long { m.long_entry_value += ev } else { m.short_entry_value += ev }
    let fee = (value_at(size, m.mark) * m.fee_bps as u128 / BPS) as u64;
    m.lp_cash += fee;
    m.fees_collected += fee;
    m.trader_collateral += collateral;
    require!(m.oi_risk() <= OI_CAP_X * m.equity().max(0) as u128, OddsError::OiCap);

    let p = &mut ctx.accounts.position;
    p.market = key;
    p.owner = ctx.accounts.user.key();
    p.side = side;
    p.size = size;
    p.entry = entry;
    p.collateral = collateral;
    p.funding_snapshot = m.funding_index(side);
    p.opened_ts = t;
    p.bump = ctx.bumps.position;
    emit_trade(m, key, p.owner, 2, side, size, entry, t);
    pull(
        &ctx.accounts.token_program,
        &ctx.accounts.user_usdc,
        &ctx.accounts.vault,
        &ctx.accounts.user,
        collateral + fee,
    )
}

#[derive(Accounts)]
pub struct ManagePosition<'info> {
    #[account(mut)]
    pub user: Signer<'info>,
    #[account(mut)]
    pub market: Box<Account<'info, Market>>,
    #[account(mut, seeds = [VAULT_SEED, market.key().as_ref()], bump = market.vault_bump)]
    pub vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = vault.mint, token::authority = user)]
    pub user_usdc: Box<Account<'info, TokenAccount>>,
    #[account(
        mut, has_one = market, constraint = position.owner == user.key() @ OddsError::Unauthorized,
        seeds = [POSITION_SEED, market.key().as_ref(), user.key().as_ref(), &[position.side]],
        bump = position.bump,
    )]
    pub position: Box<Account<'info, Position>>,
    pub token_program: Program<'info, Token>,
}

pub fn handle_add_collateral(ctx: Context<ManagePosition>, amount: u64) -> Result<()> {
    require!(amount > 0, OddsError::InvalidParam);
    let m = &mut ctx.accounts.market;
    require!(m.status == STATUS_OPEN, OddsError::MarketClosed);
    m.trader_collateral += amount;
    ctx.accounts.position.collateral += amount;
    pull(&ctx.accounts.token_program, &ctx.accounts.user_usdc, &ctx.accounts.vault, &ctx.accounts.user, amount)
}

/// Removes a position from the books; returns the amount owed to its owner (>= 0).
fn unwind(m: &mut Market, p: &Position, exit: u64, fee: u64) -> Result<u64> {
    let is_long = p.side == SIDE_YES;
    let equity = p.collateral as i128 + pnl(is_long, p.size, p.entry, exit)
        - m.funding_owed(p) as i128
        - fee as i128;
    let payout = equity.max(0) as u64;
    m.trader_collateral -= p.collateral;
    let cash = m.lp_cash as i128 + p.collateral as i128 - payout as i128;
    require!(cash >= 0, OddsError::InsufficientLiquidity);
    m.lp_cash = cash as u64;
    if equity < 0 {
        m.bad_debt += (-equity) as u64;
    }
    m.fees_collected += fee;
    Ok(payout)
}

fn remove_oi(m: &mut Market, p: &Position) {
    let ev = value_at(p.size, p.entry) as u64;
    if p.side == SIDE_YES {
        m.long_oi -= p.size;
        m.long_entry_value = m.long_entry_value.saturating_sub(ev);
    } else {
        m.short_oi -= p.size;
        m.short_entry_value = m.short_entry_value.saturating_sub(ev);
    }
}

pub fn handle_close_position(ctx: Context<ManagePosition>, limit_price: u64) -> Result<()> {
    let t = now()?;
    let key = ctx.accounts.market.key();
    let m = &mut ctx.accounts.market;
    let p = &ctx.accounts.position;
    require!(m.is_open(t), OddsError::MarketClosed);
    m.update(t);
    remove_oi(m, p);
    let fill = m.rebalance_hedge()?;
    let is_long = p.side == SIDE_YES;
    let exit = if is_long {
        m.mark.min(fill.sell_price(p.size))
    } else {
        m.mark.max(fill.buy_price(p.size)).min(PPM as u64)
    };
    if is_long {
        require!(exit >= limit_price, OddsError::Slippage);
    } else {
        require!(exit <= limit_price, OddsError::Slippage);
    }
    let fee = (value_at(p.size, m.mark) * m.fee_bps as u128 / BPS) as u64;
    let payout = unwind(m, p, exit, fee)?;
    emit_trade(m, key, p.owner, 3, p.side, p.size, exit, t);
    let m = &ctx.accounts.market;
    push(&ctx.accounts.token_program, &ctx.accounts.vault, &ctx.accounts.user_usdc, m, payout)?;
    ctx.accounts.position.close(ctx.accounts.user.to_account_info())
}

/// After resolution: settle at the final price (1.0 or 0.0).
pub fn handle_settle_position(ctx: Context<ManagePosition>) -> Result<()> {
    let t = now()?;
    let key = ctx.accounts.market.key();
    let m = &mut ctx.accounts.market;
    let p = &ctx.accounts.position;
    require!(m.status == STATUS_RESOLVED, OddsError::NotResolved);
    remove_oi(m, p);
    let final_price = m.mark;
    let payout = unwind(m, p, final_price, 0)?;
    emit_trade(m, key, p.owner, 5, p.side, p.size, final_price, t);
    let m = &ctx.accounts.market;
    push(&ctx.accounts.token_program, &ctx.accounts.vault, &ctx.accounts.user_usdc, m, payout)?;
    ctx.accounts.position.close(ctx.accounts.user.to_account_info())
}

#[derive(Accounts)]
pub struct Liquidate<'info> {
    #[account(mut)]
    pub liquidator: Signer<'info>,
    #[account(mut)]
    pub market: Box<Account<'info, Market>>,
    #[account(mut, seeds = [VAULT_SEED, market.key().as_ref()], bump = market.vault_bump)]
    pub vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = vault.mint, token::authority = liquidator)]
    pub liquidator_usdc: Box<Account<'info, TokenAccount>>,
    /// CHECKED: receives the position's rent; must be the position owner.
    #[account(mut, address = position.owner)]
    pub owner: UncheckedAccount<'info>,
    #[account(mut, token::mint = vault.mint, token::authority = position.owner)]
    pub owner_usdc: Box<Account<'info, TokenAccount>>,
    #[account(mut, has_one = market, close = owner)]
    pub position: Box<Account<'info, Position>>,
    pub token_program: Program<'info, Token>,
}

/// Permissionless. Liquidates when equity at mark < maintenance margin on jump risk.
/// Maintenance rises toward 100% as the market nears close (resolution-aware "jump margin").
/// Penalty = 5% of jump risk (half to the liquidator, half to LPs); any rest goes back to the owner.
pub fn handle_liquidate(ctx: Context<Liquidate>) -> Result<()> {
    let t = now()?;
    let key = ctx.accounts.market.key();
    let m = &mut ctx.accounts.market;
    let p = &ctx.accounts.position;
    require!(m.status == STATUS_OPEN, OddsError::MarketClosed);
    m.update(t);
    let is_long = p.side == SIDE_YES;
    let price = m.mark;
    let equity = p.collateral as i128 + pnl(is_long, p.size, p.entry, price) - m.funding_owed(p) as i128;
    let risk = jump_risk(is_long, p.size, price);
    let (_, mm) = margin_bps(hazard_bps(t, m.close_ts, m.hazard_window));
    require!(equity * (BPS as i128) < risk as i128 * mm as i128, OddsError::NotLiquidatable);
    remove_oi(m, p);
    // The trigger uses the manipulation-resistant mark, but the position is closed at the worse of
    // the mark and the hedge's actual unwind price, so the vault never books a gap between them.
    let mut exit = price;
    if m.is_open(t) {
        let fill = m.rebalance_hedge()?;
        exit = if is_long { price.min(fill.sell_price(p.size)) } else { price.max(fill.buy_price(p.size)).min(PPM as u64) };
    }
    let eq_exit = p.collateral as i128 + pnl(is_long, p.size, p.entry, exit) - m.funding_owed(p) as i128;
    let penalty = (eq_exit.max(0) as u64).min((risk as u128 * LIQ_PENALTY_BPS as u128 / BPS) as u64);
    // keepers always get at least LIQ_MIN_REWARD so bad-debt positions still get closed
    let reward = (penalty / 2).max(LIQ_MIN_REWARD);
    let total = unwind(m, p, exit, 0)?; // = max(eq_exit, 0)
    let to_owner = total - penalty;
    // the vault keeps penalty - reward (or pays the top-up); unwind already credited `collateral - total`
    let cash = m.lp_cash as i128 + penalty as i128 - reward as i128;
    require!(cash >= 0, OddsError::InsufficientLiquidity);
    m.lp_cash = cash as u64;
    emit_trade(m, key, p.owner, 4, p.side, p.size, price, t);
    let m = &ctx.accounts.market;
    push(&ctx.accounts.token_program, &ctx.accounts.vault, &ctx.accounts.liquidator_usdc, m, reward)?;
    push(&ctx.accounts.token_program, &ctx.accounts.vault, &ctx.accounts.owner_usdc, m, to_owner)
}

// ---------------------------------------------------------------- resolution

#[derive(Accounts)]
pub struct Resolve<'info> {
    pub resolver: Signer<'info>,
    #[account(mut, has_one = resolver @ OddsError::Unauthorized)]
    pub market: Account<'info, Market>,
}

pub fn handle_resolve(ctx: Context<Resolve>, outcome: u8) -> Result<()> {
    check_side(outcome)?;
    let t = now()?;
    let m = &mut ctx.accounts.market;
    require!(m.status == STATUS_OPEN, OddsError::MarketClosed);
    require!(t >= m.close_ts, OddsError::TooEarly);
    m.accrue_funding(t);
    m.status = STATUS_RESOLVED;
    m.outcome = outcome;
    m.mark = if outcome == SIDE_YES { PPM as u64 } else { 0 };
    m.last_mark_ts = t;
    let mk = m.mark;
    m.push_history(t, mk);
    m.settle_vault();
    Ok(())
}

#[derive(Accounts)]
pub struct Redeem<'info> {
    pub user: Signer<'info>,
    #[account(mut)]
    pub market: Box<Account<'info, Market>>,
    #[account(mut, seeds = [VAULT_SEED, market.key().as_ref()], bump = market.vault_bump)]
    pub vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = vault.mint, token::authority = user)]
    pub user_usdc: Box<Account<'info, TokenAccount>>,
    #[account(
        mut, has_one = market,
        seeds = [HOLDING_SEED, market.key().as_ref(), user.key().as_ref()], bump = holding.bump,
    )]
    pub holding: Box<Account<'info, Holding>>,
    pub token_program: Program<'info, Token>,
}

pub fn handle_redeem(ctx: Context<Redeem>) -> Result<()> {
    let m = &mut ctx.accounts.market;
    require!(m.status == STATUS_RESOLVED, OddsError::NotResolved);
    let h = &mut ctx.accounts.holding;
    let pay = if m.outcome == SIDE_YES { h.yes } else { h.no };
    m.holders_yes -= h.yes;
    m.holders_no -= h.no;
    h.yes = 0;
    h.no = 0;
    let m = &ctx.accounts.market;
    push(&ctx.accounts.token_program, &ctx.accounts.vault, &ctx.accounts.user_usdc, m, pay)
}

#[derive(Accounts)]
pub struct ClaimPool<'info> {
    pub creator: Signer<'info>,
    #[account(mut, has_one = creator @ OddsError::Unauthorized)]
    pub market: Box<Account<'info, Market>>,
    #[account(mut, seeds = [VAULT_SEED, market.key().as_ref()], bump = market.vault_bump)]
    pub vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = vault.mint, token::authority = creator)]
    pub creator_usdc: Box<Account<'info, TokenAccount>>,
    pub token_program: Program<'info, Token>,
}

/// After resolution the spot-pool owner (market creator) claims the pool's winning shares,
/// the initial-odds inventory and all spot fees.
pub fn handle_claim_pool(ctx: Context<ClaimPool>) -> Result<()> {
    let m = &mut ctx.accounts.market;
    require!(m.status == STATUS_RESOLVED, OddsError::NotResolved);
    let amt = m.creator_claim;
    m.creator_claim = 0;
    let m = &ctx.accounts.market;
    push(&ctx.accounts.token_program, &ctx.accounts.vault, &ctx.accounts.creator_usdc, m, amt)
}

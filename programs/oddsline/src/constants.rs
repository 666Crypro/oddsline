use anchor_lang::prelude::*;

#[constant]
pub const CONFIG_SEED: &[u8] = b"config";
#[constant]
pub const USDC_SEED: &[u8] = b"usdc";
#[constant]
pub const MARKET_SEED: &[u8] = b"market";
#[constant]
pub const VAULT_SEED: &[u8] = b"vault";
#[constant]
pub const HOLDING_SEED: &[u8] = b"holding";
#[constant]
pub const POSITION_SEED: &[u8] = b"position";
#[constant]
pub const LP_SEED: &[u8] = b"lp";

pub const USDC_DECIMALS: u8 = 6;
/// Faucet cap per call: 10,000 mock USDC.
pub const FAUCET_MAX: u64 = 10_000_000_000;
/// EMA time constant (seconds) and max mark move per update (ppm).
pub const EMA_TAU: i64 = 120;
pub const MAX_MARK_MOVE: u64 = 20_000;
/// Funding at full skew, ppm of one share per hour (0.2%/h).
pub const FUNDING_PPM_PER_HOUR: u128 = 2_000;
/// Liquidation penalty, bps of jump risk; half to the liquidator, half to the vault.
pub const LIQ_PENALTY_BPS: u64 = 500;
/// Minimum keeper reward (paid by the vault if the position has no equity left): 1 mUSDC.
pub const LIQ_MIN_REWARD: u64 = 1_000_000;
/// Open interest cap: total (long+short) jump risk <= OI_CAP_X * vault equity.
pub const OI_CAP_X: u128 = 5;
pub const MAX_QUESTION_LEN: usize = 120;
pub const HISTORY_LEN: usize = 48;
pub const MIN_SEED: u64 = 10_000_000;

use anchor_lang::prelude::*;

#[error_code]
pub enum OddsError {
    #[msg("Unauthorized")]
    Unauthorized,
    #[msg("Math overflow or invalid amount")]
    Math,
    #[msg("Market is not open for trading")]
    MarketClosed,
    #[msg("Market is not resolved yet")]
    NotResolved,
    #[msg("Market cannot be resolved before close time")]
    TooEarly,
    #[msg("Slippage limit exceeded")]
    Slippage,
    #[msg("Insufficient collateral for initial margin at this time to close")]
    InsufficientMargin,
    #[msg("Position is not liquidatable")]
    NotLiquidatable,
    #[msg("Vault liquidity is insufficient")]
    InsufficientLiquidity,
    #[msg("Open interest cap reached")]
    OiCap,
    #[msg("Invalid parameter")]
    InvalidParam,
    #[msg("Not enough shares")]
    NotEnoughShares,
}

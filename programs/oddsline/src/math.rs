//! Pure fixed-point math for Oddsline. Prices are in ppm (1_000_000 = probability 1.0).
//! Share/contract amounts and USDC amounts use 6 decimals: one share pays 1 USDC if it wins.

pub const PPM: u128 = 1_000_000;
pub const BPS: u128 = 10_000;

pub fn isqrt(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    let mut x = 1u128 << ((128 - n.leading_zeros()).div_ceil(2));
    loop {
        let y = (x + n / x) / 2;
        if y >= x {
            break;
        }
        x = y;
    }
    while x * x > n {
        x -= 1;
    }
    while (x + 1) * (x + 1) <= n {
        x += 1;
    }
    x
}

/// Spot probability of YES in a complete-set FPMM: no / (yes + no).
pub fn spot_price_yes(pool_yes: u64, pool_no: u64) -> u64 {
    let t = pool_yes as u128 + pool_no as u128;
    if t == 0 {
        return (PPM / 2) as u64;
    }
    (pool_no as u128 * PPM / t) as u64
}

/// Buy `side` (the reserve `r_in` is the bought side, `r_other` the opposite) by spending
/// `amount` collateral. Returns (shares_out, new_r_in, new_r_other).
pub fn fpmm_buy(r_in: u64, r_other: u64, amount: u64) -> Option<(u64, u64, u64)> {
    let k = r_in as u128 * r_other as u128;
    let other = r_other as u128 + amount as u128;
    let tmp_in = r_in as u128 + amount as u128;
    let new_in = k.div_ceil(other); // round in favour of the pool
    let out = tmp_in.checked_sub(new_in)?;
    Some((u64::try_from(out).ok()?, u64::try_from(new_in).ok()?, u64::try_from(other).ok()?))
}

/// Collateral needed to buy exactly `shares` of the side with reserve `r_in`.
/// Solves x^2 + x(y+n-s) - s*n = 0. Returns (cost, new_r_in, new_r_other).
pub fn fpmm_buy_exact(r_in: u64, r_other: u64, shares: u64) -> Option<(u64, u64, u64)> {
    if shares == 0 {
        return Some((0, r_in, r_other));
    }
    let y = r_in as i128;
    let n = r_other as i128;
    let s = shares as i128;
    let b = y + n - s;
    let disc = (b * b + 4 * s * n) as u128;
    let root = isqrt(disc) as i128;
    let mut x = (root - b + 1) / 2; // round up
    if x < 0 {
        x = 0;
    }
    // make sure the invariant holds after rounding
    while (y + x - s) * (n + x) < y * n {
        x += 1;
    }
    if y + x - s <= 0 {
        return None;
    }
    Some((x as u64, (y + x - s) as u64, (n + x) as u64))
}

/// Sell `shares` of the side with reserve `r_in` for collateral (burning complete sets).
/// Solves c^2 - c(y+s+n) + s*n = 0 (smaller root). Returns (collateral_out, new_r_in, new_r_other).
pub fn fpmm_sell(r_in: u64, r_other: u64, shares: u64) -> Option<(u64, u64, u64)> {
    if shares == 0 {
        return Some((0, r_in, r_other));
    }
    let y = r_in as i128;
    let n = r_other as i128;
    let s = shares as i128;
    let b = y + s + n;
    let disc = b * b - 4 * s * n;
    if disc < 0 {
        return None;
    }
    let root = isqrt(disc as u128) as i128;
    let mut c = (b - root) / 2; // round down
    while c > 0 && (y + s - c) * (n - c) < y * n {
        c -= 1;
    }
    if c >= n || c < 0 {
        return None;
    }
    Some((c as u64, (y + s - c) as u64, (n - c) as u64))
}

/// EMA step from `mark` toward `spot`: alpha = min(1, dt/tau), then the step is clamped to
/// `max_move` ppm. dt == 0 means no change, so a same-second spot push cannot move the mark.
pub fn ema_step(mark: u64, spot: u64, dt: i64, tau: i64, max_move: u64) -> u64 {
    if dt <= 0 {
        return mark;
    }
    let dt = dt.min(tau) as i128;
    let diff = spot as i128 - mark as i128;
    let mut step = diff * dt / tau as i128;
    let mm = max_move as i128;
    step = step.clamp(-mm, mm);
    (mark as i128 + step).clamp(0, PPM as i128) as u64
}

/// Hazard ramp in bps: 0 when more than `window` seconds before close, 10_000 at close.
pub fn hazard_bps(now: i64, close_ts: i64, window: i64) -> u64 {
    let left = close_ts - now;
    if left <= 0 {
        return BPS as u64;
    }
    if window <= 0 || left >= window {
        return 0;
    }
    ((window - left) as u128 * BPS / window as u128) as u64
}

/// Initial and maintenance margin rates (bps of jump risk) for a given hazard.
/// IM ramps 20% -> 100% (max leverage 5x -> 1x); MM ramps 10% -> 100%.
pub fn margin_bps(hazard: u64) -> (u64, u64) {
    let h = hazard as u128;
    let im = 2_000 + (8_000 * h / BPS);
    let mm = 1_000 + (9_000 * h / BPS);
    (im as u64, mm as u64)
}

/// Jump risk = the loss if the price gaps to the far bound: long loses size*p, short size*(1-p).
pub fn jump_risk(is_long: bool, size: u64, price: u64) -> u64 {
    let p = price as u128;
    let r = if is_long { size as u128 * p / PPM } else { size as u128 * (PPM - p) / PPM };
    r as u64
}

/// Signed PnL in collateral units.
pub fn pnl(is_long: bool, size: u64, entry: u64, price: u64) -> i128 {
    let d = price as i128 - entry as i128;
    let v = size as i128 * d / PPM as i128;
    if is_long { v } else { -v }
}

pub fn value_at(shares: u64, price: u64) -> u128 {
    shares as u128 * price as u128 / PPM
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqrt_ok() {
        for n in [0u128, 1, 2, 3, 4, 15, 16, 17, 1 << 64, u64::MAX as u128 * 7] {
            let r = isqrt(n);
            assert!(r * r <= n && (r + 1) * (r + 1) > n);
        }
    }

    #[test]
    fn buy_then_sell_never_profits() {
        let (y, n) = (1_000_000_000u64, 1_000_000_000u64);
        let (out, y1, n1) = fpmm_buy(y, n, 100_000_000).unwrap();
        assert!(out > 100_000_000); // got more than 1 share per USDC at p=0.5
        assert!(spot_price_yes(y1, n1) > 500_000);
        let (back, y2, n2) = fpmm_sell(y1, n1, out).unwrap();
        assert!(back <= 100_000_000);
        assert!(y2 as u128 * n2 as u128 >= y as u128 * n as u128);
    }

    #[test]
    fn buy_exact_matches_buy() {
        let (y, n) = (700_000_000u64, 300_000_000u64);
        let (cost, y1, n1) = fpmm_buy_exact(y, n, 50_000_000).unwrap();
        let (out, _, _) = fpmm_buy(y, n, cost).unwrap();
        assert!(out >= 50_000_000 && out <= 50_000_010);
        assert!(y1 as u128 * n1 as u128 >= y as u128 * n as u128);
    }

    #[test]
    fn ema_is_clamped_and_time_weighted() {
        assert_eq!(ema_step(500_000, 900_000, 0, 300, 20_000), 500_000);
        assert_eq!(ema_step(500_000, 900_000, 300, 300, 20_000), 520_000);
        assert_eq!(ema_step(500_000, 510_000, 150, 300, 20_000), 505_000);
    }

    #[test]
    fn leverage_decays_to_one() {
        let w = 86_400;
        assert_eq!(margin_bps(hazard_bps(0, 10 * w, w)), (2_000, 1_000));
        assert_eq!(margin_bps(hazard_bps(10 * w - w / 2, 10 * w, w)), (6_000, 5_500));
        assert_eq!(margin_bps(hazard_bps(10 * w, 10 * w, w)), (10_000, 10_000));
    }
}

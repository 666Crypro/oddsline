# Oddsline: perps on prediction-market odds (Solana)

**Trade how the probability of an event moves, long or short, with up to 5x leverage, without
locking capital until the event resolves.** One Anchor program combines a spot outcome market
(price discovery) with a perpetual on its YES probability (leverage and hedging). Positions settle
to 0 or 1 at resolution.

- **Live demo (devnet):** https://666crypro.github.io/oddsline/
- **Program (devnet):** [`DLWcSx1kvZrFyqhyHPSmB1rb2Bpbhyy3SFLMEU6hy8kL`](https://explorer.solana.com/address/DLWcSx1kvZrFyqhyHPSmB1rb2Bpbhyy3SFLMEU6hy8kL?cluster=devnet)
- **Example transactions:** [`deploy/devnet.json`](deploy/devnet.json) (deploy, init, markets, buy, sell, open, close, poke, liquidate, resolve, settle, redeem, claim)
- **Pitch video (2:52):** [`docs/demo.mp4`](docs/demo.mp4)

> Hackathon prototype on **devnet only**. The questions are demo questions, collateral is a
> mock USDC minted by the program's faucet, and nothing has real value. Not audited.

![screenshot](docs/screenshot.png)

## Why

Prediction-market traders mostly trade *changes in belief*. Today they must buy outcome shares and
hold them until resolution, with no leverage and no clean short. Perps are crypto's most liquid
primitive, and pointing one at a price bounded in [0, 1] makes risk unusually easy to reason about:
the maximum loss of every position is known when it is opened.

Existing leveraged prediction products share one weak spot: **gap risk.** Odds jump straight to 0 or 1
on news or at resolution, so leveraged positions blow through liquidation and LPs absorb the loss.
Most also rely on an off-chain price feed. Oddsline is built around those two problems.

## Three differentiators

1. **Self-hedging perp vault.** The LP vault is the counterparty to every perp, and it holds the
   *net perp skew as real outcome shares* in the same program's spot pool (`hedge == long_oi - short_oi`,
   rebalanced on every open, close and liquidation). When the longs win, the vault's YES shares pay
   for it. LP returns come from funding and fees, not from a directional bet. The spot pool is owned
   separately by the market creator, so the hedge really moves risk out of the vault. In the test
   suite, a fully collateralised long wins at resolution and the vault still ends **+72.6 mUSDC**
   (funding plus fees) instead of losing about 290.
   Traders pay their own hedge's price impact: a fill is the worse of the mark and the hedge's
   average execution price.
2. **Resolution-aware "jump margin".** Margin is charged on **jump risk**, the loss if the odds gap to
   the far bound (`size·p` for a long, `size·(1−p)` for a short). A hazard factor ramps from 0 to 1
   over each market's `hazard_window` before close:
   initial margin 20% → 100% (max leverage **5x → 1x**), maintenance 10% → 100%. Leverage decays
   automatically into the event, and the UI shows each market's leverage schedule. Liquidation is
   permissionless. The penalty is 5% of jump risk (half to the liquidator, half to LPs), and any
   remaining equity goes back to the owner.
3. **Fully on-chain index.** The mark is a clamped, time-weighted EMA of the in-program FPMM price:
   `alpha = min(1, dt/120s)`, at most **2 points per update**, and **no change within the same
   second**. A one-transaction spot push therefore can't liquidate anyone (see the
   `mark_resists_same_second_manipulation` test). There is no external oracle dependency.

Funding: `rate = 0.2%/h × |L−S|/(L+S)`, paid by the majority side into the vault.

## Architecture

```
                 ┌──────────────────────── oddsline program ────────────────────────┐
  trader ─buy/sell──▶ FPMM complete-set pool (pool_yes, pool_no) ──spot──▶ EMA mark │
                 │          ▲   hedge trades                                         │
  trader ─open/close─▶ Perp book (long_oi, short_oi, entry values, funding index)    │
                 │          │                                                         │
  LP ──deposit/withdraw─▶ Perp vault (lp_cash + hedge shares) = counterparty          │
  creator ── seeds pool, earns spot fees ── claim_pool after resolution               │
  resolver ── resolve(outcome) → mark snaps to 1/0 → settle_position / redeem         │
                 └────────────────── all collateral in one PDA token vault ───────────┘
```

Accounts (PDAs): `Config` (admin, mock-USDC mint, fee), `Market` (pool, perp book, vault, oracle,
48-point on-chain price history ring), `Position` (per owner and side), `Holding` (spot shares), `LpPosition`.

Instructions: `init_config`, `faucet`, `create_market`, `buy`, `sell`, `deposit_lp`, `withdraw_lp`,
`open_position`, `add_collateral`, `close_position`, `liquidate`, `poke`, `resolve`,
`settle_position`, `redeem`, `claim_pool`.

**Invariant checked after every test step:** the token vault balance equals the market's internal
liabilities exactly (outstanding complete sets + LP cash + trader collateral + pool fees). Outstanding
YES equals outstanding NO, and the vault's shares equal the net perp skew.

### Math (6-decimal fixed point, prices in ppm)
- Buy with `x`: mint `x` sets into the pool, pay out `y + x − k/(n + x)` (rounded in favour of the pool).
- Exact-out buy of `s` shares: `x = (−(y+n−s) + √((y+n−s)² + 4sn)) / 2`.
- Sell `s` shares: `c = ((y+s+n) − √((y+s+n)² − 4sn)) / 2` sets burned, `c` collateral out.
- Vault equity = `lp_cash + hedge shares at mark − traders' unrealized PnL`.

## Repo layout
- `programs/oddsline`: Anchor 1.2 program (`math.rs`, `state.rs`, `instructions.rs`) and LiteSVM tests.
- `sdk/`: TypeScript helpers (PDAs, margin math, liquidation price) and the IDL.
- `app/`: Vite + React frontend with wallet-adapter (Phantom, Solflare, any Wallet Standard wallet).
- `scripts/`: `seed.ts` (config, demo markets, demo traders), `bot.ts` (scripted devnet activity),
  `keeper.ts` (permissionless keeper: pokes the mark and liquidates under-margined positions),
  `lifecycle.ts` (end-to-end devnet run: news dump → liquidation → resolve → settle/redeem/claim),
  `settle-all.ts`, and `publish-pages.sh` (builds the app to the `gh-pages` branch).

## Run it
```bash
# program + tests (Rust 1.89, Solana CLI 4.x, Anchor 1.2.2)
anchor build && cargo test          # 5 math unit tests + 8 LiteSVM integration tests

# web app against devnet
cd app && npm install && npm run dev

# seed your own deployment (keypairs are read from ../.secrets, never from the repo)
npm install && npm run seed && ITER=20 npm run bot
npm run keeper        # keep running: jump margin relies on keepers de-levering positions before close
npm run lifecycle     # ~12-minute end-to-end market on devnet
```
To try the live demo: switch Phantom or Solflare to **Devnet**, get a little devnet SOL from
faucet.solana.com, click **Get 1,000 mock USDC**, then trade.

## Tests
| test | what it proves |
|---|---|
| `market_creation_sets_initial_odds` | pool priced at the requested probability; vault equity == deposit |
| `spot_buy_sell_moves_price_and_keeps_invariants` | FPMM moves price; round trip costs only fees |
| `mark_resists_same_second_manipulation` | a 3,000-USDC same-second push leaves the mark unchanged; then max 2 pts per update |
| `perps_are_self_hedged_and_pay_funding` | hedge tracks net OI through long, short and close; over-leverage rejected; funding accrues to the majority side |
| `leverage_decays_near_resolution` | 5x is rejected 1 day before close; a 3x-safe position becomes liquidatable 1h before close; owner gets the remaining equity |
| `price_drop_liquidates_leveraged_long` | news dump, then the mark converges and the position is liquidated with a reward |
| `resolution_settles_perps_spot_and_lp` | settle at 1.0, redeem 1:1, self-hedged vault ends positive, vault fully drains |
| `lp_deposit_and_withdraw_at_fair_share` | LP shares priced at equity |

## Devnet end-to-end runs

`npm run lifecycle` creates a short market, opens a 4.2x long, dumps the spot price with a whale NO buy, pokes the mark until the long is liquidatable, liquidates it, then resolves, settles, redeems and claims. All transactions are in [`deploy/devnet.json`](deploy/devnet.json).

| Run | Market | Liquidation | Vault cash after resolution (seeded 10,000 mUSDC) |
|---|---|---|---|
| 1 (before the liquidation fix, no keeper running) | `FK2vL8Jh…` | yes | 9,268.95 (bad debt 603.5 from an unliquidated short) |
| 2 (current program + keeper) | `CynZ2YAv…` | after 4 pokes | 9,922.23 (−0.78%) |

Run 2 is the honest steady-state result: the vault still pays the keeper reward and the gap between mark and unwind price, so LP returns depend on fees and funding outweighing gap risk.

## Limitations and next steps
**Unscheduled gaps.** Jump margin handles the *scheduled* gap at resolution. A sudden spot move bigger
than a position's margin (for example the 40%-of-pool-depth dump in `price_drop_liquidates_leveraged_long`)
is liquidated at the real unwind price, and the shortfall is recorded on-chain as `bad_debt`, paid by the
vault from fees and funding. The test asserts the vault never loses more than that recorded gap. Next
steps: an insurance buffer, and margin that widens with spot-to-mark divergence and realised volatility.
Opening or closing at a stale mark is not exploitable, because fills use the worse of the mark and the
hedge's real execution price.

Single resolver per market (next step: optimistic or UMA-style resolution); one position per side per wallet;
no cross-margin; the history ring holds only 48 points (next step: an indexer); the hedge trades against the
market's own pool (next step: routing to external venues); and it is not audited.

## License
MIT

import { useCallback, useEffect, useMemo, useState } from "react";
import { AnchorProvider, BN } from "@anchor-lang/core";
import { useAnchorWallet, useConnection } from "@solana/wallet-adapter-react";
import * as WUI from "@solana/wallet-adapter-react-ui";
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const WalletMultiButton = (WUI as any).WalletMultiButton;
import { Keypair, PublicKey } from "@solana/web3.js";
import * as sdk from "../../sdk/index";
import { Chart, LeverageSchedule } from "./Charts";

type Program = ReturnType<typeof sdk.program>;
type MarketAcc = Awaited<ReturnType<Program["account"]["market"]["fetch"]>>;
type PositionAcc = Awaited<ReturnType<Program["account"]["position"]["fetch"]>>;
type HoldingAcc = Awaited<ReturnType<Program["account"]["holding"]["fetch"]>>;
type LpAcc = Awaited<ReturnType<Program["account"]["lpPosition"]["fetch"]>>;
interface MarketRow { key: PublicKey; m: MarketAcc }

const n = (b: BN | number) => (typeof b === "number" ? b : Number(b.toString()));
const usd = (v: number, d = 2) => (v / sdk.USDC).toLocaleString(undefined, { maximumFractionDigits: d, minimumFractionDigits: d });
const pct = (ppm: number, d = 1) => `${((ppm / sdk.PPM) * 100).toFixed(d)}%`;
const spotOf = (m: MarketAcc) => {
  const y = n(m.poolYes), no = n(m.poolNo);
  return y + no === 0 ? (m.status === 1 ? n(m.mark) : 500_000) : (no * sdk.PPM) / (y + no);
};
const nowS = () => Math.floor(Date.now() / 1000);
const explorerTx = (s: string) => `https://explorer.solana.com/tx/${s}?cluster=devnet`;
const explorerAddr = (k: PublicKey) => `https://explorer.solana.com/address/${k.toBase58()}?cluster=devnet`;

function equity(m: MarketAcc): number {
  const p = n(m.mark), q = sdk.PPM - p;
  const assets = n(m.lpCash) + (n(m.vaultYes) * p) / sdk.PPM + (n(m.vaultNo) * q) / sdk.PPM;
  const tp = (n(m.longOi) * p) / sdk.PPM - n(m.longEntryValue) + n(m.shortEntryValue) - (n(m.shortOi) * p) / sdk.PPM;
  return assets - tp;
}
function fundingPerHour(m: MarketAcc): { rate: number; payer: string } {
  const l = n(m.longOi), s = n(m.shortOi);
  if (l + s === 0 || l === s) return { rate: 0, payer: "none" };
  return { rate: (0.2 * Math.abs(l - s)) / (l + s), payer: l > s ? "longs" : "shorts" };
}
/** Estimate the hedge's average fill (YES-probability) for opening `size` on `side`. */
function estimateFill(m: MarketAcc, isLong: boolean, size: number): number {
  const y = n(m.poolYes), no = n(m.poolNo);
  const [rin, rother] = isLong ? [y, no] : [no, y];
  const b = rin + rother - size;
  const x = (-b + Math.sqrt(b * b + 4 * size * rother)) / 2; // collateral to buy `size` of that side
  const avg = x / size; // price of that side
  const fillYes = isLong ? avg : 1 - avg;
  const mark = n(m.mark) / sdk.PPM;
  return (isLong ? Math.max(mark, fillYes) : Math.min(mark, fillYes)) * sdk.PPM;
}
function timeLeft(ts: number) {
  const s = ts - nowS();
  if (s <= 0) return "closed";
  const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), mi = Math.floor((s % 3600) / 60);
  return d > 0 ? `${d}d ${h}h` : h > 0 ? `${h}h ${mi}m` : `${mi}m`;
}

function useProgram(): { prog: Program; wallet: ReturnType<typeof useAnchorWallet> } {
  const { connection } = useConnection();
  const wallet = useAnchorWallet();
  return useMemo(() => {
    const w = wallet ?? {
      publicKey: Keypair.generate().publicKey,
      signTransaction: async () => { throw new Error("Connect a wallet"); },
      signAllTransactions: async () => { throw new Error("Connect a wallet"); },
    };
    const provider = new AnchorProvider(connection, w as never, { commitment: "confirmed" });
    return { prog: sdk.program(provider), wallet };
  }, [connection, wallet]);
}

export default function App() {
  const { prog, wallet } = useProgram();
  const { connection } = useConnection();
  const [markets, setMarkets] = useState<MarketRow[]>([]);
  const [sel, setSel] = useState<string | null>(null);
  const [status, setStatus] = useState<{ msg: string; sig?: string; err?: boolean } | null>(null);
  const [usdc, setUsdc] = useState<number | null>(null);
  const [sol, setSol] = useState<number | null>(null);
  const [tick, setTick] = useState(0);

  const refresh = useCallback(() => setTick((t) => t + 1), []);
  useEffect(() => { const i = setInterval(refresh, 20_000); return () => clearInterval(i); }, [refresh]);
  const [rpcBusy, setRpcBusy] = useState(false);
  useEffect(() => {
    prog.account.market.all().then((all) => {
      const rows = all.map((a) => ({ key: a.publicKey, m: a.account })).sort((a, b) => n(a.m.id) - n(b.m.id));
      setMarkets(rows);
      if (!sel && rows.length) setSel(rows[0].key.toBase58());
      setRpcBusy(false);
    }).catch(() => setRpcBusy(true)); // keep the last data; public devnet RPC sometimes rate-limits
    if (wallet) {
      connection.getTokenAccountBalance(sdk.ata(wallet.publicKey)).then((b) => setUsdc(Number(b.value.amount)))
        .catch((e) => { if (/could not find account|Invalid param/i.test(String(e))) setUsdc(0); });
      connection.getBalance(wallet.publicKey).then(setSol).catch(() => setSol(null));
    }
  }, [prog, wallet, connection, tick, sel]);

  const run = useCallback(async (label: string, f: () => Promise<string>) => {
    setStatus({ msg: `${label}: confirm in your wallet…` });
    try {
      const sig = await f();
      setStatus({ msg: `${label}: confirmed`, sig });
      refresh();
    } catch (e) {
      const s = String((e as Error)?.message ?? e);
      const m = s.match(/Error Message: ([^.]+)/);
      setStatus({ msg: `${label} failed: ${m ? m[1] : s.slice(0, 220)}`, err: true });
    }
  }, [refresh]);

  const faucet = () => wallet && run("Mint 1,000 mock USDC", () =>
    prog.methods.faucet(new BN(1_000 * sdk.USDC)).accountsPartial({
      user: wallet.publicKey, config: sdk.configPda(), usdcMint: sdk.usdcMintPda(), userUsdc: sdk.ata(wallet.publicKey),
    }).rpc());

  const current = markets.find((r) => r.key.toBase58() === sel);

  return (
    <div className="wrap">
      <header>
        <div className="brand">
          <span className="logo">Oddsline</span>
          <span className="tag">perps on prediction-market odds</span>
          <span className="badge">Solana devnet · demo money only</span>
          {rpcBusy && <span className="muted small">RPC busy, retrying…</span>}
        </div>
        <div className="hdr-right">
          {wallet && (
            <div className="bal">
              <span>{usdc === null ? "…" : usd(usdc)} mUSDC</span>
              <span className="muted">{sol === null ? "" : `${(sol / 1e9).toFixed(3)} SOL`}</span>
              <button onClick={faucet}>Get 1,000 mock USDC</button>
            </div>
          )}
          <WalletMultiButton />
        </div>
      </header>
      {wallet && sol !== null && sol < 5_000_000 && (
        <div className="note">Your wallet needs a little <b>devnet</b> SOL for fees. Set your wallet to Devnet and get some at{" "}
          <a href="https://faucet.solana.com" target="_blank" rel="noreferrer">faucet.solana.com</a>.</div>
      )}
      {status && (
        <div className={`status ${status.err ? "err" : ""}`}>
          {status.msg} {status.sig && <a href={explorerTx(status.sig)} target="_blank" rel="noreferrer">view tx ↗</a>}
          <button className="x" onClick={() => setStatus(null)}>×</button>
        </div>
      )}
      <div className="grid">
        <aside>
          <h3>Markets</h3>
          {markets.map(({ key, m }) => {
            const lev = sdk.maxLeverage(nowS(), n(m.closeTs), n(m.hazardWindow));
            return (
              <div key={key.toBase58()} className={`mcard ${key.toBase58() === sel ? "on" : ""}`} onClick={() => setSel(key.toBase58())}>
                <div className="q">{m.question}</div>
                <div className="row">
                  <span className="big">{pct(n(m.mark), 0)}</span>
                  <span className="muted">{m.status === 1 ? `resolved ${m.outcome === 0 ? "YES" : "NO"}` : `max ${lev.toFixed(1)}x · ${timeLeft(n(m.closeTs))}`}</span>
                </div>
              </div>
            );
          })}
          {!markets.length && <div className="muted">Loading markets from devnet…</div>}
          <p className="muted small">Program <a href={explorerAddr(sdk.PROGRAM_ID)} target="_blank" rel="noreferrer">{sdk.PROGRAM_ID.toBase58().slice(0, 8)}…</a></p>
        </aside>
        <main>{current ? <MarketView key={current.key.toBase58()} row={current} prog={prog} run={run} tick={tick} /> : null}</main>
      </div>
      <footer>
        Oddsline is a hackathon prototype on Solana <b>devnet</b>. Demo questions, mock USDC, no real value. Not audited.{" "}
        <a href="https://github.com/666Crypro/oddsline" target="_blank" rel="noreferrer">Source on GitHub</a>
      </footer>
    </div>
  );
}

function MarketView({ row, prog, run, tick }: {
  row: MarketRow; prog: Program; tick: number;
  run: (label: string, f: () => Promise<string>) => Promise<void>;
}) {
  const { key, m } = row;
  const wallet = useAnchorWallet();
  const [positions, setPositions] = useState<(PositionAcc | null)[]>([null, null]);
  const [holding, setHolding] = useState<HoldingAcc | null>(null);
  const [lp, setLp] = useState<LpAcc | null>(null);
  const [tab, setTab] = useState<"perp" | "spot" | "lp">("perp");

  useEffect(() => {
    if (!wallet) return;
    const u = wallet.publicKey;
    Promise.all([0, 1].map((s) => prog.account.position.fetchNullable(sdk.positionPda(key, u, s)))).then(setPositions);
    prog.account.holding.fetchNullable(sdk.holdingPda(key, u)).then(setHolding);
    prog.account.lpPosition.fetchNullable(sdk.lpPda(key, u)).then(setLp);
  }, [wallet, prog, key, tick]);

  const now = nowS();
  const close = n(m.closeTs), win = n(m.hazardWindow);
  const hazard = sdk.hazardBps(now, close, win);
  const { im, mm } = sdk.marginBps(hazard);
  const mark = n(m.mark), spot = spotOf(m);
  const fund = fundingPerHour(m);
  const eq = equity(m);
  const open = m.status === 0 && now < close;
  const base = wallet ? { user: wallet.publicKey, market: key, vault: sdk.vaultPda(key), userUsdc: sdk.ata(wallet.publicKey) } : null;

  const history = useMemo(() => {
    const h = m.history.map((p) => ({ ts: n(p.ts), mark: p.mark, spot: p.spot })).filter((p) => p.ts > 0);
    return h.sort((a, b) => a.ts - b.ts);
  }, [m]);

  return (
    <div>
      <h2>{m.question}</h2>
      <div className="stats">
        <Stat label="Mark (EMA)" v={pct(mark)} hint="Perps settle on this. Clamped EMA of the on-chain pool price: max 2 pts per update, no change within the same second." />
        <Stat label="Spot (pool)" v={pct(spot)} />
        <Stat label="Max leverage now" v={`${(10_000 / im).toFixed(2)}x`} hint={`Initial margin ${im / 100}% · maintenance ${mm / 100}% of jump risk`} />
        <Stat label={m.status === 1 ? "Resolved" : "Closes in"} v={m.status === 1 ? (m.outcome === 0 ? "YES" : "NO") : timeLeft(close)} />
        <Stat label="Open interest" v={`${usd(n(m.longOi), 0)} L / ${usd(n(m.shortOi), 0)} S`} />
        <Stat label="Funding" v={fund.rate ? `${fund.rate.toFixed(3)}%/h` : "0"} hint={fund.rate ? `${fund.payer} pay the vault` : "balanced"} />
        <Stat label="Vault hedge" v={`${n(m.hedge) >= 0 ? usd(n(m.hedge), 0) + " YES" : usd(-n(m.hedge), 0) + " NO"}`} hint="Vault holds the net perp skew as outcome shares" />
        <Stat label="Perp vault equity" v={`${usd(eq, 0)} mUSDC`} />
      </div>
      <div className="charts">
        <div className="panel"><h4>Odds history (on-chain ring buffer)</h4><Chart points={history} /></div>
        <div className="panel"><h4>Leverage schedule (jump margin)</h4><LeverageSchedule closeTs={close} window={win} created={n(m.createdTs)} /></div>
      </div>

      {!wallet && <div className="note">Connect Phantom or Solflare (set to <b>Devnet</b>) to trade with mock USDC.</div>}

      {wallet && base && (
        <>
          <div className="tabs">
            {(["perp", "spot", "lp"] as const).map((t) => (
              <button key={t} className={tab === t ? "on" : ""} onClick={() => setTab(t)}>
                {t === "perp" ? "Perp on odds" : t === "spot" ? "Spot YES/NO" : "Vault LP"}
              </button>
            ))}
          </div>
          {tab === "perp" && m.status === 0 && <PerpTicket m={m} open={open} im={im} mm={mm} onOpen={(side, size, coll, limit) => run(`Open ${side === 0 ? "long" : "short"}`, () =>
            prog.methods.openPosition(side, new BN(size), new BN(coll), new BN(limit))
              .accountsPartial({ ...base, position: sdk.positionPda(key, wallet.publicKey, side) }).rpc())} />}
          {tab === "spot" && <SpotTicket open={open} holding={holding}
            onBuy={(side, amt) => run(`Buy ${side === 0 ? "YES" : "NO"}`, () =>
              prog.methods.buy(side, new BN(amt), new BN(0)).accountsPartial({ ...base, holding: sdk.holdingPda(key, wallet.publicKey) }).rpc())}
            onSell={(side, sh) => run(`Sell ${side === 0 ? "YES" : "NO"}`, () =>
              prog.methods.sell(side, new BN(sh), new BN(0)).accountsPartial({ ...base, holding: sdk.holdingPda(key, wallet.publicKey) }).rpc())} />}
          {tab === "lp" && <LpTicket m={m} lp={lp} eq={eq}
            onDeposit={(amt) => run("Deposit to vault", () => prog.methods.depositLp(new BN(amt)).accountsPartial({ ...base, lpPosition: sdk.lpPda(key, wallet.publicKey) }).rpc())}
            onWithdraw={(sh) => run("Withdraw from vault", () => prog.methods.withdrawLp(new BN(sh)).accountsPartial({ ...base, lpPosition: sdk.lpPda(key, wallet.publicKey) }).rpc())} />}

          <h3>Your positions</h3>
          <table>
            <thead><tr><th>Side</th><th>Size</th><th>Entry</th><th>Collateral</th><th>PnL @ mark</th><th>Funding owed</th><th>Liq. price now</th><th></th></tr></thead>
            <tbody>
              {positions.map((p, side) => p && (() => {
                const isLong = side === 0;
                const pnl = ((isLong ? 1 : -1) * n(p.size) * (mark - n(p.entry))) / sdk.PPM;
                const idx = isLong ? m.cumFundingLong : m.cumFundingShort;
                const owed = (n(p.size) * Math.max(0, n(idx) - n(p.fundingSnapshot))) / 1e12;
                const liq = sdk.liquidationPrice(isLong, n(p.size), n(p.entry), n(p.collateral) - owed, mm);
                return (
                  <tr key={side}>
                    <td className={isLong ? "g" : "r"}>{isLong ? "LONG" : "SHORT"} YES</td>
                    <td>{usd(n(p.size), 0)}</td><td>{pct(n(p.entry))}</td><td>{usd(n(p.collateral))}</td>
                    <td className={pnl >= 0 ? "g" : "r"}>{usd(pnl)}</td><td>{usd(owed)}</td><td>{pct(liq)}</td>
                    <td>
                      {open && <button onClick={() => run("Close position", () => prog.methods.closePosition(new BN(isLong ? 0 : sdk.PPM))
                        .accountsPartial({ ...base, position: sdk.positionPda(key, wallet.publicKey, side) }).rpc())}>Close</button>}
                      {open && <button onClick={() => { const a = prompt("Add collateral (mUSDC)", "50"); if (a) run("Add collateral", () => prog.methods.addCollateral(new BN(Math.round(Number(a) * sdk.USDC)))
                        .accountsPartial({ ...base, position: sdk.positionPda(key, wallet.publicKey, side) }).rpc()); }}>+ Margin</button>}
                      {m.status === 1 && <button onClick={() => run("Settle", () => prog.methods.settlePosition()
                        .accountsPartial({ ...base, position: sdk.positionPda(key, wallet.publicKey, side) }).rpc())}>Settle</button>}
                    </td>
                  </tr>
                );
              })())}
              {!positions[0] && !positions[1] && <tr><td colSpan={8} className="muted">No open perp positions.</td></tr>}
            </tbody>
          </table>
          {holding && (n(holding.yes) > 0 || n(holding.no) > 0) && (
            <p>Spot shares: {usd(n(holding.yes))} YES · {usd(n(holding.no))} NO{" "}
              {m.status === 1 && <button onClick={() => run("Redeem", () => prog.methods.redeem()
                .accountsPartial({ user: wallet.publicKey, market: key, vault: sdk.vaultPda(key), userUsdc: sdk.ata(wallet.publicKey), holding: sdk.holdingPda(key, wallet.publicKey) }).rpc())}>Redeem winners</button>}
            </p>
          )}
          {m.resolver.equals(wallet.publicKey) && m.status === 0 && now >= close && (
            <p>You are the resolver: <button onClick={() => run("Resolve YES", () => prog.methods.resolve(0).accountsPartial({ resolver: wallet.publicKey, market: key }).rpc())}>Resolve YES</button>
              <button onClick={() => run("Resolve NO", () => prog.methods.resolve(1).accountsPartial({ resolver: wallet.publicKey, market: key }).rpc())}>Resolve NO</button></p>
          )}
        </>
      )}
      <p className="muted small">Market <a href={explorerAddr(key)} target="_blank" rel="noreferrer">{key.toBase58()}</a></p>
    </div>
  );
}

function Stat({ label, v, hint }: { label: string; v: string; hint?: string }) {
  return <div className="stat" title={hint}><div className="muted small">{label}</div><div className="sv">{v}</div>{hint && <div className="muted tiny">{hint}</div>}</div>;
}

function PerpTicket({ m, open, im, mm, onOpen }: {
  m: MarketAcc; open: boolean; im: number; mm: number;
  onOpen: (side: number, size: number, coll: number, limit: number) => void;
}) {
  const [side, setSide] = useState(0);
  const [coll, setColl] = useState("100");
  const maxLev = 10_000 / im;
  const [lev, setLev] = useState(Math.min(3, maxLev));
  const L = Math.min(lev, maxLev);
  const c = Math.max(0, Number(coll) || 0) * sdk.USDC;
  const isLong = side === 0;
  const mark = n(m.mark);
  const riskPerShare = (isLong ? mark : sdk.PPM - mark) / sdk.PPM;
  let size = riskPerShare > 0 ? Math.floor((c * L) / riskPerShare) : 0;
  const fill = size > 0 ? estimateFill(m, isLong, size) : mark;
  // re-size on the estimated fill so initial margin still holds
  const rps2 = (isLong ? fill : sdk.PPM - fill) / sdk.PPM;
  if (rps2 > 0) size = Math.floor((c * L * 0.995) / rps2);
  const liq = sdk.liquidationPrice(isLong, size, fill, c, mm);
  const fee = (size * mark / sdk.PPM) * n(m.feeBps) / 10_000;
  const limit = isLong ? Math.min(sdk.PPM, Math.round(fill * 1.03)) : Math.round(fill * 0.97);
  return (
    <div className="ticket">
      <div className="seg">
        <button className={isLong ? "on g" : ""} onClick={() => setSide(0)}>Long odds (YES ↑)</button>
        <button className={!isLong ? "on r" : ""} onClick={() => setSide(1)}>Short odds (YES ↓)</button>
      </div>
      <label>Collateral (mUSDC)<input value={coll} onChange={(e) => setColl(e.target.value)} /></label>
      <label>Leverage on jump risk: <b>{L.toFixed(2)}x</b> (max {maxLev.toFixed(2)}x now)
        <input type="range" min={1} max={Math.max(1, maxLev)} step={0.05} value={L} onChange={(e) => setLev(Number(e.target.value))} /></label>
      <div className="kv"><span>Size</span><b>{usd(size, 0)} shares</b></div>
      <div className="kv"><span>Est. fill (incl. hedge impact)</span><b>{pct(fill, 2)}</b></div>
      <div className="kv"><span>Max loss if odds gap to {isLong ? "0%" : "100%"}</span><b>{usd(Math.min(c, size * (isLong ? fill : sdk.PPM - fill) / sdk.PPM))} mUSDC</b></div>
      <div className="kv"><span>Liquidation price (at today's margin)</span><b>{pct(liq, 1)}</b></div>
      <div className="kv"><span>Fee</span><b>{usd(fee)} mUSDC</b></div>
      <button className="primary" disabled={!open || size < 1000} onClick={() => onOpen(side, size, c, limit)}>
        {open ? `Open ${isLong ? "long" : "short"}` : "Market closed"}
      </button>
      <p className="muted tiny">Leverage decays automatically toward 1x as the event approaches (jump margin), so a news gap to 0/1 can't blow through margin into LP losses.</p>
    </div>
  );
}

function SpotTicket({ open, holding, onBuy, onSell }: {
  open: boolean; holding: HoldingAcc | null;
  onBuy: (side: number, amt: number) => void; onSell: (side: number, shares: number) => void;
}) {
  const [amt, setAmt] = useState("50");
  const a = Math.round((Number(amt) || 0) * sdk.USDC);
  return (
    <div className="ticket">
      <label>Amount (mUSDC to spend, or shares to sell)<input value={amt} onChange={(e) => setAmt(e.target.value)} /></label>
      <div className="seg">
        <button className="g" disabled={!open} onClick={() => onBuy(0, a)}>Buy YES</button>
        <button className="r" disabled={!open} onClick={() => onBuy(1, a)}>Buy NO</button>
        <button disabled={!open || !holding || n(holding.yes) < a} onClick={() => onSell(0, a)}>Sell YES</button>
        <button disabled={!open || !holding || n(holding.no) < a} onClick={() => onSell(1, a)}>Sell NO</button>
      </div>
      <p className="muted tiny">Fixed-product complete-set pool. Each winning share redeems for 1 mUSDC after resolution.</p>
    </div>
  );
}

function LpTicket({ m, lp, eq, onDeposit, onWithdraw }: {
  m: MarketAcc; lp: LpAcc | null; eq: number;
  onDeposit: (amt: number) => void; onWithdraw: (shares: number) => void;
}) {
  const [amt, setAmt] = useState("500");
  const shares = lp ? n(lp.shares) : 0;
  const total = n(m.lpShares);
  const mine = total ? (shares * eq) / total : 0;
  return (
    <div className="ticket">
      <p>The perp vault is the counterparty to every perp. It holds the net skew as real outcome shares, so it stays solvent
        whichever side wins. LPs earn fees and funding rather than taking a directional bet.</p>
      <div className="kv"><span>Your vault value</span><b>{usd(mine)} mUSDC</b></div>
      <label>Deposit (mUSDC)<input value={amt} onChange={(e) => setAmt(e.target.value)} /></label>
      <div className="seg">
        <button disabled={m.status !== 0} onClick={() => onDeposit(Math.round(Number(amt) * sdk.USDC))}>Deposit</button>
        <button disabled={!shares} onClick={() => onWithdraw(shares)}>Withdraw all</button>
      </div>
    </div>
  );
}

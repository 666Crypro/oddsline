// Scripted demo activity on devnet so charts have history and README has example txs.
// Usage: ITER=30 npm run bot
import { BN } from "@anchor-lang/core";
import fs from "node:fs";
import * as sdk from "../sdk/index";
import { explorer, loadKey, provider, sleep } from "./common";

const ITER = Number(process.env.ITER ?? 20);
const traders = [0, 1, 2].map((i) => loadKey(`demo-trader-${i}.json`));
const examples: Record<string, string> = {};
const rnd = (a: number, b: number) => a + Math.random() * (b - a);

async function step(i: number) {
  const kp = traders[i % traders.length];
  const prog = sdk.program(provider(kp));
  const cfg = await prog.account.config.fetch(sdk.configPda());
  const n = cfg.marketCount.toNumber();
  const id = Math.floor(Math.random() * n);
  const market = sdk.marketPda(id);
  const m = await prog.account.market.fetch(market);
  if (m.status !== 0 || m.closeTs.toNumber() < Date.now() / 1000) return;
  const common = { user: kp.publicKey, market, vault: sdk.vaultPda(market), userUsdc: sdk.ata(kp.publicKey) };
  const r = Math.random();
  const side = Math.random() < 0.5 ? sdk.SIDE_YES : sdk.SIDE_NO;
  if (r < 0.45) {
    const amt = Math.round(rnd(50, 600));
    const sig = await prog.methods.buy(side, new BN(amt * sdk.USDC), new BN(0))
      .accountsPartial({ ...common, holding: sdk.holdingPda(market, kp.publicKey) }).rpc();
    examples.buy ??= explorer(sig);
    console.log(`#${i} buy ${side ? "NO" : "YES"} ${amt} on m${id}`);
  } else if (r < 0.6) {
    const h = await prog.account.holding.fetchNullable(sdk.holdingPda(market, kp.publicKey));
    const sh = h ? (h.yes.gt(h.no) ? { s: 0, v: h.yes } : { s: 1, v: h.no }) : null;
    if (!sh || sh.v.isZero()) return;
    const sig = await prog.methods.sell(sh.s, sh.v.divn(2), new BN(0))
      .accountsPartial({ ...common, holding: sdk.holdingPda(market, kp.publicKey) }).rpc();
    examples.sell ??= explorer(sig);
    console.log(`#${i} sell half on m${id}`);
  } else {
    const pos = sdk.positionPda(market, kp.publicKey, side);
    const existing = await prog.account.position.fetchNullable(pos);
    if (existing) {
      const sig = await prog.methods.closePosition(new BN(side === 0 ? 0 : sdk.PPM))
        .accountsPartial({ ...common, position: pos }).rpc();
      examples.closePosition ??= explorer(sig);
      console.log(`#${i} close ${side ? "short" : "long"} on m${id}`);
    } else {
      const size = Math.round(rnd(200, 1500));
      const lev = rnd(1.5, 3.5);
      const now = Date.now() / 1000;
      const maxLev = sdk.maxLeverage(now, m.closeTs.toNumber(), m.hazardWindow.toNumber());
      const L = Math.min(lev, maxLev * 0.9);
      const p = m.mark.toNumber() / sdk.PPM;
      const risk = side === 0 ? size * (p + 0.03) : size * (1 - p + 0.03);
      const coll = Math.ceil(risk / L);
      const sig = await prog.methods
        .openPosition(side, new BN(size * sdk.USDC), new BN(coll * sdk.USDC), new BN(side === 0 ? sdk.PPM : 0))
        .accountsPartial({ ...common, position: pos }).rpc();
      examples.openPosition ??= explorer(sig);
      console.log(`#${i} open ${side ? "short" : "long"} ${size} @${L.toFixed(1)}x on m${id}`);
    }
  }
}

async function main() {
  for (let i = 0; i < ITER; i++) {
    try { await step(i); } catch (e) { console.log(`#${i} skipped: ${String(e).split("\n")[0].slice(0, 160)}`); }
    // poke every market so the EMA mark and the on-chain history ring keep moving
    if (i % 3 === 2) {
      const prog = sdk.program(provider(traders[0]));
      const n = (await prog.account.config.fetch(sdk.configPda())).marketCount.toNumber();
      for (let id = 0; id < n; id++) {
        try {
          const sig = await prog.methods.poke().accountsPartial({ market: sdk.marketPda(id) }).rpc();
          examples.poke ??= explorer(sig);
        } catch { /* closed */ }
      }
    }
    await sleep(Number(process.env.SLEEP_MS ?? 35_000));
  }
  const f = "deploy/devnet.json";
  const prev = JSON.parse(fs.readFileSync(f, "utf8"));
  fs.writeFileSync(f, JSON.stringify({ ...prev, examples: { ...examples, ...(prev.examples ?? {}) } }, null, 2));
  console.log("bot done", examples);
}
main();

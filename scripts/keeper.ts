// Permissionless keeper: pokes markets (EMA mark + funding) and liquidates any position whose
// equity at the mark is below maintenance margin. Maintenance rises to 100% of jump risk at close,
// so the keeper de-levers everyone before resolution. Usage: npm run keeper  (LOOPS=0 = forever)
import * as sdk from "../sdk/index";
import { explorer, loadKey, provider, sleep } from "./common";

const keeper = loadKey(process.env.KEEPER_KEY ?? "devnet-deployer.json");
const prog = sdk.program(provider(keeper));
const LOOPS = Number(process.env.LOOPS ?? 0);
const PPM = sdk.PPM;

async function once() {
  const now = Math.floor(Date.now() / 1000);
  const markets = new Map((await prog.account.market.all()).map((m) => [m.publicKey.toBase58(), m.account]));
  for (const [k, m] of markets) {
    if (m.status === 0 && now < m.closeTs.toNumber()) {
      try { await prog.methods.poke().accountsPartial({ market: new (await import("@solana/web3.js")).PublicKey(k) }).rpc(); } catch { /* ignore */ }
    }
  }
  const positions = await prog.account.position.all();
  for (const { publicKey, account: p } of positions) {
    const m = markets.get(p.market.toBase58());
    if (!m || m.status !== 0) continue;
    const isLong = p.side === 0;
    const mark = m.mark.toNumber();
    const size = p.size.toNumber(), entry = p.entry.toNumber();
    const idx = BigInt((isLong ? m.cumFundingLong : m.cumFundingShort).toString());
    const owed = Number((BigInt(size) * (idx - BigInt(p.fundingSnapshot.toString()))) / 1_000_000_000_000n);
    const pnl = ((isLong ? 1 : -1) * size * (mark - entry)) / PPM;
    const equity = p.collateral.toNumber() + pnl - owed;
    const risk = isLong ? (size * mark) / PPM : (size * (PPM - mark)) / PPM;
    const { mm } = sdk.marginBps(sdk.hazardBps(now, m.closeTs.toNumber(), m.hazardWindow.toNumber()));
    if (equity * 10_000 < risk * mm * 0.999) {
      try {
        const sig = await prog.methods.liquidate().accountsPartial({
          liquidator: keeper.publicKey, market: p.market, vault: sdk.vaultPda(p.market), liquidatorUsdc: sdk.ata(keeper.publicKey),
          owner: p.owner, ownerUsdc: sdk.ata(p.owner), position: publicKey,
        }).rpc();
        console.log(new Date().toISOString(), "liquidated", publicKey.toBase58(), explorer(sig));
      } catch (e) {
        console.log("liquidate failed", publicKey.toBase58(), String(e).split("\n")[0].slice(0, 120));
      }
    }
  }
}

for (let i = 0; LOOPS === 0 || i < LOOPS; i++) {
  try { await once(); } catch (e) { console.log("loop error", String(e).slice(0, 120)); }
  await sleep(Number(process.env.SLEEP_MS ?? 30_000));
}

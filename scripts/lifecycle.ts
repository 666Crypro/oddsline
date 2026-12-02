// End-to-end lifecycle on devnet: create a short market, liquidate a leveraged long after a
// news dump, then resolve, settle, redeem and claim. Records explorer links in deploy/devnet.json.
import { BN } from "@anchor-lang/core";
import fs from "node:fs";
import * as sdk from "../sdk/index";
import { explorer, loadKey, provider, sleep } from "./common";

const admin = loadKey("devnet-deployer.json");
const [t0, t1, t2] = [0, 1, 2].map((i) => loadKey(`demo-trader-${i}.json`));
const P = (k = admin) => sdk.program(provider(k));
const out: Record<string, string> = {};
const CLOSE_IN = Number(process.env.CLOSE_IN ?? 720);

async function main() {
  const prog = P();
  for (let i = 0; i < 4; i++) {
    await prog.methods.faucet(new BN(10_000 * sdk.USDC)).accountsPartial({
      user: admin.publicKey, config: sdk.configPda(), usdcMint: sdk.usdcMintPda(), userUsdc: sdk.ata(admin.publicKey),
    }).rpc();
  }
  const cfg = await prog.account.config.fetch(sdk.configPda());
  const market = sdk.marketPda(cfg.marketCount.toNumber());
  const close = Math.floor(Date.now() / 1000) + CLOSE_IN;
  out.createMarket = explorer(await prog.methods
    .createMarket("[Demo] Lifecycle: closes ~12 min after creation, resolver picks YES", new BN(close), new BN(CLOSE_IN - 120),
      new BN(500_000), new BN(20_000 * sdk.USDC), new BN(10_000 * sdk.USDC))
    .accountsPartial({
      creator: admin.publicKey, config: sdk.configPda(), market, vault: sdk.vaultPda(market),
      usdcMint: sdk.usdcMintPda(), creatorUsdc: sdk.ata(admin.publicKey), lpPosition: sdk.lpPda(market, admin.publicKey),
    }).rpc());
  console.log("market", market.toBase58());
  const base = (k: typeof admin) => ({ user: k.publicKey, market, vault: sdk.vaultPda(market), userUsdc: sdk.ata(k.publicKey) });

  // 1) leveraged long, 4.5x on jump risk
  const size = 2_000 * sdk.USDC;
  out.openLong = explorer(await P(t0).methods.openPosition(0, new BN(size), new BN(240 * sdk.USDC), new BN(sdk.PPM))
    .accountsPartial({ ...base(t0), position: sdk.positionPda(market, t0.publicKey, 0) }).rpc());
  console.log("opened 4.2x long");
  // 2) "news": a whale buys NO heavily
  out.whaleBuyNo = explorer(await prog.methods.buy(1, new BN(9_000 * sdk.USDC), new BN(0))
    .accountsPartial({ ...base(admin), holding: sdk.holdingPda(market, admin.publicKey) }).rpc());
  // 3) the mark converges (max 2 pts per update), then anyone can liquidate
  for (let i = 0; i < 30 && !out.liquidate; i++) {
    await sleep(20_000);
    const sig = await prog.methods.poke().accountsPartial({ market }).rpc();
    out.poke ??= explorer(sig);
    if (!(await prog.account.position.fetchNullable(sdk.positionPda(market, t0.publicKey, 0)))) {
      out.liquidate = "liquidated by the keeper bot (see keeper log)";
      break;
    }
    try {
      out.liquidate = explorer(await prog.methods.liquidate().accountsPartial({
        liquidator: admin.publicKey, market, vault: sdk.vaultPda(market), liquidatorUsdc: sdk.ata(admin.publicKey),
        owner: t0.publicKey, ownerUsdc: sdk.ata(t0.publicKey), position: sdk.positionPda(market, t0.publicKey, 0),
      }).rpc());
      console.log("liquidated after", i + 1, "pokes");
    } catch { /* not yet */ }
  }
  // 4) a fully collateralised long and a spot YES buyer
  out.openFullLong = explorer(await P(t1).methods.openPosition(0, new BN(500 * sdk.USDC), new BN(500 * sdk.USDC), new BN(sdk.PPM))
    .accountsPartial({ ...base(t1), position: sdk.positionPda(market, t1.publicKey, 0) }).rpc());
  out.spotBuyYes = explorer(await P(t2).methods.buy(0, new BN(100 * sdk.USDC), new BN(0))
    .accountsPartial({ ...base(t2), holding: sdk.holdingPda(market, t2.publicKey) }).rpc());
  // 5) wait for close, resolve YES, settle, redeem, claim
  while (Date.now() / 1000 < close + 5) await sleep(10_000);
  out.resolve = explorer(await prog.methods.resolve(0).accountsPartial({ resolver: admin.publicKey, market }).rpc());
  out.settle = explorer(await P(t1).methods.settlePosition()
    .accountsPartial({ ...base(t1), position: sdk.positionPda(market, t1.publicKey, 0) }).rpc());
  out.redeem = explorer(await P(t2).methods.redeem()
    .accountsPartial({ ...base(t2), holding: sdk.holdingPda(market, t2.publicKey) }).rpc());
  out.claimPool = explorer(await prog.methods.claimPool().accountsPartial({
    creator: admin.publicKey, market, vault: sdk.vaultPda(market), creatorUsdc: sdk.ata(admin.publicKey),
  }).rpc());
  const m = await prog.account.market.fetch(market);
  console.log("vault lp_cash after resolution", m.lpCash.toString(), "(seeded 10000000000)");
  const f = "deploy/devnet.json";
  const prev = JSON.parse(fs.readFileSync(f, "utf8"));
  const key = prev.lifecycle ? "lifecycle2" : "lifecycle";
  prev[key] = { market: market.toBase58(), ...out, vaultCashAfter: m.lpCash.toString() };
  fs.writeFileSync(f, JSON.stringify(prev, null, 2));
  console.log(out);
}
main().catch((e) => { console.error(e); process.exit(1); });

// Seeds the devnet deployment: config + mock-USDC mint, demo markets, funded demo traders.
// Usage: npm run seed   (keys read from ../.secrets, never from the repo)
import { BN } from "@anchor-lang/core";
import { LAMPORTS_PER_SOL, SystemProgram, Transaction } from "@solana/web3.js";
import fs from "node:fs";
import * as sdk from "../sdk/index";
import { acct, explorer, loadKey, loadOrCreateKey, provider } from "./common";

const admin = loadKey("devnet-deployer.json");
const prov = provider(admin);
const prog = sdk.program(prov);
const conn = prov.connection;
const log: Record<string, unknown> = {};

async function faucet(kp = admin, amount = 10_000) {
  const p = sdk.program(provider(kp));
  return p.methods
    .faucet(new BN(amount * sdk.USDC))
    .accountsPartial({
      user: kp.publicKey, config: sdk.configPda(), usdcMint: sdk.usdcMintPda(),
      userUsdc: sdk.ata(kp.publicKey),
    })
    .rpc();
}

const DAY = 86_400;
const now = Math.floor(Date.now() / 1000);
const MARKETS = [
  { q: "[Demo] Will SOL close above $200 on Dec 31, 2026 (UTC)?", p: 0.42, close: Date.UTC(2026, 11, 31, 23, 59) / 1000, w: 3 * DAY },
  { q: "[Demo] Will BTC close 2026 above $120,000?", p: 0.55, close: Date.UTC(2026, 11, 31, 23, 59) / 1000, w: 3 * DAY },
  { q: "[Demo] Will ETH/BTC be above 0.03 on Dec 15, 2026?", p: 0.3, close: Date.UTC(2026, 11, 15, 23, 59) / 1000, w: 2 * DAY },
  { q: "[Demo] Fast market: closes 3 hours after creation (shows leverage decay)", p: 0.5, close: now + 3 * 3600, w: 2 * 3600 },
];

async function main() {
  const cfgInfo = await conn.getAccountInfo(sdk.configPda());
  if (!cfgInfo) {
    const sig = await prog.methods.initConfig(30)
      .accountsPartial({ admin: admin.publicKey, config: sdk.configPda(), usdcMint: sdk.usdcMintPda() })
      .rpc();
    log.initConfig = explorer(sig);
    console.log("init_config", sig);
  }
  let cfg = await prog.account.config.fetch(sdk.configPda());
  const bal = await conn.getTokenAccountBalance(sdk.ata(admin.publicKey)).catch(() => null);
  const have = bal ? Number(bal.value.amount) / sdk.USDC : 0;
  for (let i = 0; i < Math.ceil((150_000 - have) / 10_000); i++) await faucet();
  console.log("admin mock USDC ready");

  const created: string[] = [];
  if (cfg.marketCount.toNumber() === 0) {
    for (const mk of MARKETS) {
      cfg = await prog.account.config.fetch(sdk.configPda());
      const market = sdk.marketPda(cfg.marketCount.toNumber());
      const sig = await prog.methods
        .createMarket(mk.q, new BN(Math.floor(mk.close)), new BN(mk.w), new BN(Math.round(mk.p * sdk.PPM)),
          new BN(20_000 * sdk.USDC), new BN(10_000 * sdk.USDC))
        .accountsPartial({
          creator: admin.publicKey, config: sdk.configPda(), market, vault: sdk.vaultPda(market),
          usdcMint: sdk.usdcMintPda(), creatorUsdc: sdk.ata(admin.publicKey),
          lpPosition: sdk.lpPda(market, admin.publicKey),
        })
        .rpc();
      console.log("create_market", market.toBase58(), sig);
      created.push(explorer(sig));
    }
    log.createMarkets = created;
  }

  // Demo traders (devnet only): a little SOL for fees + mock USDC.
  const traders = [0, 1, 2].map((i) => loadOrCreateKey(`demo-trader-${i}.json`));
  for (const t of traders) {
    const lamports = await conn.getBalance(t.publicKey);
    if (lamports < 0.03 * LAMPORTS_PER_SOL) {
      const tx = new Transaction().add(
        SystemProgram.transfer({ fromPubkey: admin.publicKey, toPubkey: t.publicKey, lamports: 0.06 * LAMPORTS_PER_SOL }),
      );
      await prov.sendAndConfirm(tx);
    }
    const tb = await conn.getTokenAccountBalance(sdk.ata(t.publicKey)).catch(() => null);
    if (!tb || Number(tb.value.amount) < 2_000 * sdk.USDC) await faucet(t, 10_000);
    console.log("trader", t.publicKey.toBase58());
  }
  log.program = acct(sdk.PROGRAM_ID);
  log.config = acct(sdk.configPda());
  log.usdcMint = acct(sdk.usdcMintPda());
  fs.mkdirSync("deploy", { recursive: true });
  const prev = fs.existsSync("deploy/devnet.json") ? JSON.parse(fs.readFileSync("deploy/devnet.json", "utf8")) : {};
  fs.writeFileSync("deploy/devnet.json", JSON.stringify({ ...prev, ...log }, null, 2));
  console.log("done");
}

main().catch((e) => { console.error(e); process.exit(1); });

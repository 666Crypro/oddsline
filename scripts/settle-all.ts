// Settles every demo-trader position and redeems holdings on resolved markets (devnet housekeeping).
import * as sdk from "../sdk/index";
import { explorer, loadKey, provider } from "./common";

const traders = [0, 1, 2].map((i) => loadKey(`demo-trader-${i}.json`));
const prog = sdk.program(provider(traders[0]));
const markets = (await prog.account.market.all()).filter((m) => m.account.status === 1);
for (const { publicKey: market } of markets) {
  for (const t of traders) {
    const p = sdk.program(provider(t));
    const base = { user: t.publicKey, market, vault: sdk.vaultPda(market), userUsdc: sdk.ata(t.publicKey) };
    for (const side of [0, 1]) {
      const pos = sdk.positionPda(market, t.publicKey, side);
      if (await p.account.position.fetchNullable(pos)) {
        console.log("settle", explorer(await p.methods.settlePosition().accountsPartial({ ...base, position: pos }).rpc()));
      }
    }
    const h = await p.account.holding.fetchNullable(sdk.holdingPda(market, t.publicKey));
    if (h && (!h.yes.isZero() || !h.no.isZero())) {
      console.log("redeem", explorer(await p.methods.redeem().accountsPartial({ ...base, holding: sdk.holdingPda(market, t.publicKey) }).rpc()));
    }
  }
  const m = await prog.account.market.fetch(market);
  console.log(market.toBase58(), "longOi", m.longOi.toString(), "shortOi", m.shortOi.toString(), "lpCash", m.lpCash.toString(), "badDebt", m.badDebt.toString());
}

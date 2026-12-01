import { AnchorProvider, Wallet } from "@anchor-lang/core";
import { Connection, Keypair, PublicKey } from "@solana/web3.js";
import fs from "node:fs";
import path from "node:path";

export const RPC = process.env.RPC_URL ?? "https://api.devnet.solana.com";
// Keypairs live OUTSIDE the repo (never committed). Default: ../.secrets
export const SECRETS = process.env.ODDSLINE_SECRETS ?? path.resolve(process.cwd(), "../.secrets");

export function loadKey(file: string): Keypair {
  return Keypair.fromSecretKey(Uint8Array.from(JSON.parse(fs.readFileSync(path.join(SECRETS, file), "utf8"))));
}
export function loadOrCreateKey(file: string): Keypair {
  const p = path.join(SECRETS, file);
  if (!fs.existsSync(p)) {
    const k = Keypair.generate();
    fs.writeFileSync(p, JSON.stringify(Array.from(k.secretKey)), { mode: 0o600 });
  }
  return loadKey(file);
}
export function provider(kp: Keypair): AnchorProvider {
  const conn = new Connection(RPC, "confirmed");
  return new AnchorProvider(conn, new Wallet(kp), { commitment: "confirmed" });
}
export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
export const explorer = (sig: string) => `https://explorer.solana.com/tx/${sig}?cluster=devnet`;
export const acct = (k: PublicKey) => `https://explorer.solana.com/address/${k.toBase58()}?cluster=devnet`;

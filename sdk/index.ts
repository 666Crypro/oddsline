// Minimal TypeScript SDK for the Oddsline program (shared by scripts and the web app).
import { AnchorProvider, BN, Program } from "@anchor-lang/core";
import { PublicKey } from "@solana/web3.js";
import idl from "./idl.json";
import type { Oddsline } from "./idl-types";

export const PROGRAM_ID = new PublicKey(idl.address);
export const PPM = 1_000_000;
export const USDC = 1_000_000;
export const SIDE_YES = 0;
export const SIDE_NO = 1;
export const TOKEN_PROGRAM_ID = new PublicKey("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
export const ASSOCIATED_TOKEN_PROGRAM_ID = new PublicKey("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");

const enc = (s: string) => new TextEncoder().encode(s);
const u64le = (n: number | bigint) => {
  const b = new Uint8Array(8);
  new DataView(b.buffer).setBigUint64(0, BigInt(n), true);
  return b;
};
const pda = (seeds: Uint8Array[]) => PublicKey.findProgramAddressSync(seeds, PROGRAM_ID)[0];

export const configPda = () => pda([enc("config")]);
export const usdcMintPda = () => pda([enc("usdc")]);
export const marketPda = (id: number | bigint) => pda([enc("market"), u64le(id)]);
export const vaultPda = (m: PublicKey) => pda([enc("vault"), m.toBytes()]);
export const holdingPda = (m: PublicKey, u: PublicKey) => pda([enc("holding"), m.toBytes(), u.toBytes()]);
export const lpPda = (m: PublicKey, u: PublicKey) => pda([enc("lp"), m.toBytes(), u.toBytes()]);
export const positionPda = (m: PublicKey, u: PublicKey, side: number) =>
  pda([enc("position"), m.toBytes(), u.toBytes(), new Uint8Array([side])]);
export const ata = (owner: PublicKey, mint = usdcMintPda()) =>
  PublicKey.findProgramAddressSync(
    [owner.toBytes(), TOKEN_PROGRAM_ID.toBytes(), mint.toBytes()],
    ASSOCIATED_TOKEN_PROGRAM_ID,
  )[0];

export function program(provider: AnchorProvider): Program<Oddsline> {
  return new Program<Oddsline>(idl as Oddsline, provider);
}

// ---- risk helpers mirrored from programs/oddsline/src/math.rs ----
export function hazardBps(now: number, closeTs: number, window: number): number {
  const left = closeTs - now;
  if (left <= 0) return 10_000;
  if (window <= 0 || left >= window) return 0;
  return Math.floor(((window - left) * 10_000) / window);
}
export function marginBps(h: number): { im: number; mm: number } {
  return { im: 2_000 + Math.floor((8_000 * h) / 10_000), mm: 1_000 + Math.floor((9_000 * h) / 10_000) };
}
export const maxLeverage = (now: number, closeTs: number, window: number) =>
  10_000 / marginBps(hazardBps(now, closeTs, window)).im;
export const jumpRisk = (isLong: boolean, size: number, price: number) =>
  isLong ? (size * price) / PPM : (size * (PPM - price)) / PPM;

/** Price at which a position's equity hits maintenance margin (at the current hazard). */
export function liquidationPrice(isLong: boolean, size: number, entry: number, collateral: number, mmBps: number): number {
  // long: C + s(p-e) = mm*s*p  =>  p = (s*e - C) / (s*(1-mm))
  // short: C + s(e-p) = mm*s*(1-p) => p = (C + s*e - mm*s) / (s*(1-mm))
  const m = mmBps / 10_000;
  const s = size / USDC, e = entry / PPM, c = collateral / USDC;
  if (m >= 1) return isLong ? e : e;
  const p = isLong ? (s * e - c) / (s * (1 - m)) : (c + s * e - m * s) / (s * (1 - m));
  return Math.min(1, Math.max(0, p)) * PPM;
}

export { BN };

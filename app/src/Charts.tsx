import * as sdk from "../../sdk/index";

export function Chart({ points }: { points: { ts: number; mark: number; spot: number }[] }) {
  const W = 520, H = 180, P = 28;
  if (points.length < 2) return <div className="muted">Not enough history yet.</div>;
  const t0 = points[0].ts, t1 = points[points.length - 1].ts || t0 + 1;
  const vals = points.flatMap((p) => [p.mark, p.spot]);
  let lo = Math.min(...vals), hi = Math.max(...vals);
  const pad = Math.max(20_000, (hi - lo) * 0.15);
  lo = Math.max(0, lo - pad); hi = Math.min(sdk.PPM, hi + pad);
  const x = (t: number) => P + ((t - t0) / Math.max(1, t1 - t0)) * (W - P * 2);
  const y = (v: number) => H - P + -((v - lo) / Math.max(1, hi - lo)) * (H - P * 2);
  const path = (k: "mark" | "spot") => points.map((p, i) => `${i ? "L" : "M"}${x(p.ts).toFixed(1)},${y(p[k]).toFixed(1)}`).join(" ");
  const fmt = (t: number) => new Date(t * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return (
    <svg viewBox={`0 0 ${W} ${H}`} className="chart">
      {[lo, (lo + hi) / 2, hi].map((v) => (
        <g key={v}><line x1={P} x2={W - P} y1={y(v)} y2={y(v)} className="gridl" /><text x={2} y={y(v) + 4} className="axis">{((v / sdk.PPM) * 100).toFixed(0)}%</text></g>
      ))}
      <path d={path("spot")} className="spot" />
      <path d={path("mark")} className="mark" />
      <text x={P} y={H - 6} className="axis">{fmt(t0)}</text>
      <text x={W - P - 30} y={H - 6} className="axis">{fmt(t1)}</text>
      <text x={W - 150} y={14} className="axis"><tspan className="lg-mark">━ mark (EMA)</tspan>  <tspan className="lg-spot">┅ spot</tspan></text>
    </svg>
  );
}

export function LeverageSchedule({ closeTs, window, created }: { closeTs: number; window: number; created: number }) {
  const W = 520, H = 180, P = 28;
  const start = Math.min(created, closeTs - window * 1.5);
  const now = Date.now() / 1000;
  const pts: [number, number][] = [];
  for (let i = 0; i <= 60; i++) {
    const t = start + ((closeTs - start) * i) / 60;
    pts.push([t, 10_000 / sdk.marginBps(sdk.hazardBps(t, closeTs, window)).im]);
  }
  const x = (t: number) => P + ((t - start) / (closeTs - start)) * (W - P * 2);
  const y = (l: number) => H - P - ((l - 1) / 4) * (H - P * 2);
  const d = pts.map(([t, l], i) => `${i ? "L" : "M"}${x(t).toFixed(1)},${y(l).toFixed(1)}`).join(" ");
  const nx = x(Math.min(Math.max(now, start), closeTs));
  return (
    <svg viewBox={`0 0 ${W} ${H}`} className="chart">
      {[1, 3, 5].map((l) => (<g key={l}><line x1={P} x2={W - P} y1={y(l)} y2={y(l)} className="gridl" /><text x={4} y={y(l) + 4} className="axis">{l}x</text></g>))}
      <path d={d} className="mark" />
      <line x1={nx} x2={nx} y1={P - 10} y2={H - P} className="now" />
      <text x={nx + 4} y={P} className="axis">now</text>
      <text x={P} y={H - 6} className="axis">{new Date(start * 1000).toLocaleDateString()}</text>
      <text x={W - P - 60} y={H - 6} className="axis">close</text>
    </svg>
  );
}

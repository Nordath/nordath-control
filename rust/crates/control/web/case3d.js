// The case of the Fans page, in 3D. The parts are built once from what the program says of the case (`layout.case`), then drawn with a key light that
// casts shadows, the light of a dark studio, and the shade of nearby parts. One hidden WebGL canvas is kept for the life of the page: the case is drawn
// there and copied, so a redraw of the page neither blinks nor opens another context.
const dist3 = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const unit3 = (a) => { const l = Math.hypot(...a) || 1; return a.map((v) => v / l); };

const Case3D = (() => {
  const TAU = Math.PI * 2;
  const add = (a, b) => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
  const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
  const mul = (a, k) => [a[0] * k, a[1] * k, a[2] * k];
  const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
  const X = [1, 0, 0], Y = [0, 1, 0], Z = [0, 0, 1];
  const linear = (v) => Math.pow(v, 2.2);
  const hex = (s) => [1, 3, 5].map((i) => linear(parseInt(s.slice(i, i + 2), 16) / 255));

  // ---------- what the parts are made of: colour, roughness, metal, light of its own
  const mat = (c, rough, metal, glow = 0) => ({ c: typeof c === 'string' ? hex(c) : c, rough, metal, glow });
  const M = {
    steel: mat('#2a2b31', 0.46, 0.5), inner: mat('#212227', 0.58, 0.3), rail: mat('#3b3c43', 0.34, 0.75), rubber: mat('#101115', 0.9, 0),
    plastic: mat('#18191d', 0.5, 0), blade: mat('#4a4c54', 0.34, 0), frame: mat('#292a2f', 0.48, 0), pcb: mat('#15171d', 0.42, 0.1),
    heatsink: mat('#575961', 0.38, 0.85), fin: mat('#a4a8b4', 0.3, 0.95), nickel: mat('#c9ccd6', 0.18, 1), shroud: mat('#33343a', 0.4, 0.45),
    chip: mat('#0d0e12', 0.3, 0), slot: mat('#08090b', 0.45, 0), pin: mat('#c8a24b', 0.3, 1), cable: mat('#17181d', 0.75, 0), line: mat('#5b7cff', 0.5, 0, 2.2),
  };

  // ---------- shapes, as triangles: position, normal, colour, (roughness, metal, glow)
  class Mesh {
    constructor() { this.v = []; }
    p(p, n, m) { this.v.push(p[0], p[1], p[2], n[0], n[1], n[2], m.c[0], m.c[1], m.c[2], m.rough, m.metal, m.glow); }
    tri(a, b, c, na, nb, nc, m) { this.p(a, na, m); this.p(b, nb, m); this.p(c, nc, m); }
    quad(a, b, c, d, n, m, nb, nc, nd) { this.tri(a, b, c, n, nb || n, nc || n, m); this.tri(a, c, d, n, nc || n, nd || n, m); }
    // a block with its edges eased, along the axes or along `ax`
    box(c, h, m, e = 0.02, ax = [X, Y, Z]) {
      e = Math.min(e, h[0] * 0.6, h[1] * 0.6, h[2] * 0.6);
      const at = (s, inset) => add(c, add(add(mul(ax[0], s[0] * (h[0] - (inset === 0 ? 0 : e))), mul(ax[1], s[1] * (h[1] - (inset === 1 ? 0 : e)))), mul(ax[2], s[2] * (h[2] - (inset === 2 ? 0 : e)))));
      for (let i = 0; i < 3; i++) {
        const j = (i + 1) % 3, k = (i + 2) % 3;
        const sg = (a, b, d) => { const s = [0, 0, 0]; s[i] = a; s[j] = b; s[k] = d; return s; };
        for (const s of [-1, 1]) {
          const n = mul(ax[i], s);
          this.quad(at(sg(s, -1, -1), i), at(sg(s, 1, -1), i), at(sg(s, 1, 1), i), at(sg(s, -1, 1), i), n, m);
          for (const q of [-1, 1]) { // the eased edge between the faces i and j
            const a = sg(s, q, -1), b = sg(s, q, 1), nj = mul(ax[j], q);
            this.quad(at(a, i), at(b, i), at(b, j), at(a, j), n, m, n, nj, nj);
            const o = sg(s, q, 1);
            if (i === 0) for (const d of [-1, 1]) { o[k] = d; this.tri(at(o, 0), at(o, 1), at(o, 2), n, nj, mul(ax[2], d), m); }
          }
        }
      }
    }
    // a ring or a disc across `n`
    ring(c, u, v, n, r0, r1, m, segs = 40) {
      for (let i = 0; i < segs; i++) {
        const q = (t, r) => add(c, add(mul(u, Math.cos(t) * r), mul(v, Math.sin(t) * r))), t0 = (i / segs) * TAU, t1 = ((i + 1) / segs) * TAU;
        if (r0 <= 0) this.tri(c, q(t0, r1), q(t1, r1), n, n, n, m); else this.quad(q(t0, r0), q(t1, r0), q(t1, r1), q(t0, r1), n, m);
      }
    }
    // the side of a cylinder (or a cone) from `a` to `b`
    tube(a, b, r0, r1, m, segs = 20, inside = false) {
      const n = unit3(sub(b, a)), [u, v] = across(n);
      for (let i = 0; i < segs; i++) {
        const d = (k) => add(mul(u, Math.cos((k / segs) * TAU)), mul(v, Math.sin((k / segs) * TAU))), d0 = d(i), d1 = d(i + 1), s = inside ? -1 : 1;
        this.quad(add(a, mul(d0, r0)), add(a, mul(d1, r0)), add(b, mul(d1, r1)), add(b, mul(d0, r1)), mul(d0, s), m, mul(d1, s), mul(d1, s), mul(d0, s));
      }
    }
    rod(a, b, r, m, segs = 20) { const n = unit3(sub(b, a)), [u, v] = across(n); this.tube(a, b, r, r, m, segs); this.ring(a, u, v, mul(n, -1), 0, r, m, segs); this.ring(b, u, v, n, 0, r, m, segs); }
    // a cable through points, rounded by a Catmull-Rom curve
    cable(pts, r, m, segs = 8) {
      const P = [pts[0], ...pts, pts[pts.length - 1]], path = [];
      for (let i = 1; i < P.length - 2; i++) for (let k = 0; k < 10; k++) {
        const t = k / 10, [a, b, c, d] = [P[i - 1], P[i], P[i + 1], P[i + 2]];
        path.push([0, 1, 2].map((q) => 0.5 * (2 * b[q] + (c[q] - a[q]) * t + (2 * a[q] - 5 * b[q] + 4 * c[q] - d[q]) * t * t + (3 * b[q] - a[q] - 3 * c[q] + d[q]) * t * t * t)));
      }
      path.push(pts[pts.length - 1]);
      let [u] = across(unit3(sub(path[1], path[0])));
      const rings = path.map((p, i) => {
        const n = unit3(sub(path[Math.min(i + 1, path.length - 1)], path[Math.max(i - 1, 0)]));
        u = unit3(sub(u, mul(n, dot(u, n))));
        const v = cross(n, u);
        return Array.from({ length: segs + 1 }, (_, k) => { const d = add(mul(u, Math.cos((k / segs) * TAU)), mul(v, Math.sin((k / segs) * TAU))); return [add(p, mul(d, r)), d]; });
      });
      for (let i = 0; i + 1 < rings.length; i++) for (let k = 0; k < segs; k++) {
        const [a, b, c, d] = [rings[i][k], rings[i][k + 1], rings[i + 1][k + 1], rings[i + 1][k]];
        this.quad(a[0], b[0], c[0], d[0], a[1], m, b[1], c[1], d[1]);
      }
    }
    // another mesh, put at `o` along the axes `u`, `v`, `n` and scaled; what is drawn in `swap` takes the colour `tint`
    place(mesh, o, u, v, n, k, tint) {
      const s = mesh.v;
      const turn = (x, y, z) => [u[0] * x + v[0] * y + n[0] * z, u[1] * x + v[1] * y + n[1] * z, u[2] * x + v[2] * y + n[2] * z];
      for (let i = 0; i < s.length; i += 12) {
        const p = turn(s[i] * k, s[i + 1] * k, s[i + 2] * k), q = turn(s[i + 3], s[i + 4], s[i + 5]), t = s[i + 11] < 0;
        this.v.push(o[0] + p[0], o[1] + p[1], o[2] + p[2], q[0], q[1], q[2], t ? tint[0] : s[i + 6], t ? tint[1] : s[i + 7], t ? tint[2] : s[i + 8], s[i + 9], s[i + 10], Math.abs(s[i + 11]));
      }
    }
  }
  const across = (n) => { const u = unit3(cross(n, Math.abs(n[1]) < 0.9 ? Y : X)); return [u, cross(n, u)]; };

  // ---------- a fan of radius 1 across z, its air going to +z: a frame, a lit ring, blades that twist, a hub held by four arms behind
  const TINT = { c: [1, 1, 1], rough: 0.5, metal: 0, glow: -1.5 };
  function blades(a, count, rIn, rOut, lift) {
    const NR = 7, NC = 5;
    for (let b = 0; b < count; b++) {
      const at = (i, j) => {
        const f = i / NR, g = j / NC, r = rIn + (rOut - rIn) * f, t = (b / count) * TAU + 0.62 * f * f + (g - 0.5) * (0.62 - 0.1 * f) * (TAU / count) * 1.55;
        return [Math.cos(t) * r, Math.sin(t) * r, (g - 0.5) * 2 * lift * (1 - 0.35 * f) + 0.035 * Math.sin(g * Math.PI)];
      };
      const nm = (i, j) => { const e = 0.05; return unit3(cross(sub(at(i + e, j), at(i - e, j)), sub(at(i, j + e), at(i, j - e)))); };
      for (let i = 0; i < NR; i++) for (let j = 0; j < NC; j++) a.quad(at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1), nm(i, j), M.blade, nm(i + 1, j), nm(i + 1, j + 1), nm(i, j + 1));
    }
  }
  const FAN = (() => {
    const a = new Mesh(), T = 0.2, S = 1.13, C = 0.16, SEG = 72;
    const edge = (t) => { // where a ray at the angle t leaves a square with round corners
      const d = [Math.cos(t), Math.sin(t)], k = S / Math.max(Math.abs(d[0]), Math.abs(d[1])), p = [d[0] * k, d[1] * k], q = S - C;
      if (Math.abs(p[0]) <= q || Math.abs(p[1]) <= q) return { p, n: Math.abs(d[0]) > Math.abs(d[1]) ? [Math.sign(d[0]), 0] : [0, Math.sign(d[1])] };
      const c = [Math.sign(d[0]) * q, Math.sign(d[1]) * q], m = d[0] * c[0] + d[1] * c[1], w = m + Math.sqrt(Math.max(0, m * m - (2 * q * q - C * C))), e = [d[0] * w, d[1] * w];
      return { p: e, n: [(e[0] - c[0]) / C, (e[1] - c[1]) / C] };
    };
    for (let i = 0; i < SEG; i++) {
      const t0 = (i / SEG) * TAU, t1 = ((i + 1) / SEG) * TAU, e0 = edge(t0), e1 = edge(t1), at = (t, r, z) => [Math.cos(t) * r, Math.sin(t) * r, z];
      for (const s of [-1, 1]) {
        a.quad(at(t0, 1, s * T), at(t1, 1, s * T), [...e1.p, s * T], [...e0.p, s * T], [0, 0, s], M.frame);
        a.quad(at(t0, 0.935, s * (T - 0.035)), at(t1, 0.935, s * (T - 0.035)), at(t1, 1, s * T), at(t0, 1, s * T), [0, 0, s], TINT);
      }
      a.quad([...e0.p, -T], [...e1.p, -T], [...e1.p, T], [...e0.p, T], [...e0.n, 0], M.frame, [...e1.n, 0], [...e1.n, 0], [...e0.n, 0]);
    }
    a.tube([0, 0, -T + 0.035], [0, 0, T - 0.035], 0.935, 0.935, M.frame, SEG, true);
    blades(a, 9, 0.28, 0.905, 0.13);
    a.tube([0, 0, -0.13], [0, 0, 0.13], 0.3, 0.3, M.plastic, 36);
    a.tube([0, 0, -0.155], [0, 0, -0.13], 0.27, 0.3, M.plastic, 36); a.ring([0, 0, -0.155], X, Y, [0, 0, -1], 0, 0.27, M.plastic); a.ring([0, 0, -0.158], X, Y, [0, 0, -1], 0, 0.15, TINT);
    a.ring([0, 0, 0.19], X, Y, Z, 0, 0.32, M.plastic); a.ring([0, 0, 0.193], X, Y, Z, 0, 0.15, TINT); a.tube([0, 0, 0.13], [0, 0, 0.19], 0.32, 0.32, M.plastic, 36);
    for (let i = 0; i < 4; i++) { const t = (i / 4) * TAU + 0.5, d = [Math.cos(t), Math.sin(t), 0], n = [-d[1], d[0], 0]; a.box(add(mul(d, 0.63), [0, 0, 0.165]), [0.32, 0.028, 0.025], M.frame, 0.008, [d, n, Z]); }
    for (const x of [-1, 1]) for (const y of [-1, 1]) for (const s of [-1, 1]) { a.ring([x * 0.965, y * 0.965, s * (T + 0.004)], X, Y, [0, 0, s], 0.055, 0.115, M.rubber, 18); a.ring([x * 0.965, y * 0.965, s * (T + 0.002)], X, Y, [0, 0, s], 0, 0.055, M.nickel, 14); }
    return a;
  })();
  // the fan of a graphics card: no frame, more blades, tied by a ring at the tip
  const CARDFAN = (() => {
    const a = new Mesh();
    a.ring([0, 0, 0.1], X, Y, [0, 0, -1], 0, 1.04, M.slot, 48);
    blades(a, 11, 0.26, 0.93, 0.1);
    a.tube([0, 0, -0.1], [0, 0, 0.1], 0.94, 0.94, M.blade, 48); a.tube([0, 0, -0.1], [0, 0, 0.1], 0.965, 0.965, M.blade, 48); a.ring([0, 0, -0.1], X, Y, [0, 0, -1], 0.94, 0.965, M.blade, 48);
    a.tube([0, 0, -0.11], [0, 0, 0.1], 0.28, 0.28, M.plastic, 32); a.ring([0, 0, -0.11], X, Y, [0, 0, -1], 0, 0.28, M.heatsink, 32); a.ring([0, 0, -0.112], X, Y, [0, 0, -1], 0.2, 0.22, M.plastic, 32);
    a.tube([0, 0, -0.16], [0, 0, 0.1], 1.04, 1.04, M.shroud, 48, true); a.ring([0, 0, -0.16], X, Y, [0, 0, -1], 1.04, 1.1, M.heatsink, 48);
    return a;
  })();

  // ---------- the case and what is in it. The front is at +x, the window at -z, the motherboard stands against +z
  function build(cs, lay) {
    const a = new Mesh(), [D, H, W] = cs.dims, x = D / 2, y = H / 2, z = W / 2;
    const at = (p) => [(0.5 - p[0]) * D, (p[1] - 0.5) * H];
    // the frame, the floor, the feet
    for (const sy of [-1, 1]) for (const sz of [-1, 1]) a.box([0, sy * (y - 0.03), sz * (z - 0.03)], [x, 0.05, 0.05], M.rail, 0.018);
    for (const sx of [-1, 1]) for (const sz of [-1, 1]) a.box([sx * (x - 0.03), 0, sz * (z - 0.03)], [0.05, y, 0.05], M.rail, 0.018);
    for (const sx of [-1, 1]) for (const sy of [-1, 1]) a.box([sx * (x - 0.03), sy * (y - 0.03), 0], [0.05, 0.05, z], M.rail, 0.018);
    a.box([0, -y - 0.005, 0], [x - 0.04, 0.02, z - 0.04], M.steel, 0.01);
    for (const sx of [-1, 1]) for (const sz of [-1, 1]) { a.box([sx * x * 0.8, -y - 0.1, sz * z * 0.78], [0.3, 0.09, 0.12], M.plastic, 0.04); a.box([sx * x * 0.8, -y - 0.2, sz * z * 0.78], [0.26, 0.025, 0.09], M.rubber, 0.01); }
    // the button and the sockets, on the front end of the top
    a.rod([x - 0.2, y, -z + 0.2], [x - 0.2, y + 0.045, -z + 0.2], 0.075, M.heatsink, 28); a.ring([x - 0.2, y + 0.047, -z + 0.2], X, Z, Y, 0.045, 0.055, M.line, 24);
    [0.42, 0.62, 0.82].forEach((o, i) => a.box([x - 0.2, y + 0.022, -z + o], [i === 2 ? 0.025 : 0.035, 0.004, i === 2 ? 0.05 : 0.07], M.slot, 0.002));

    // the rear: steel below and beside the fan, the board's sockets, the card's slots
    const wall = (y0, y1, z0, z1, m = M.steel) => a.box([-x + 0.02, (y0 + y1) / 2, (z0 + z1) / 2], [0.02, (y1 - y0) / 2, (z1 - z0) / 2], m, 0.006);
    wall(-0.3, y - 0.05, 0.56, 0.62); wall(1.95, y - 0.05, 0.62, z - 0.05); wall(-0.3, 0.45, 0.62, z - 0.05);
    wall(-1.72, -0.3, -z + 0.05, -0.32); wall(-1.72, -0.3, 0.96, z - 0.05); wall(-1.84, -1.72, -z + 0.05, z - 0.05); wall(-y + 0.05, -1.84, -z + 0.05, -0.78); wall(-y + 0.05, -1.84, 0.78, z - 0.05);
    a.box([-x + 0.045, 1.2, 0.87], [0.02, 0.75, 0.25], M.heatsink, 0.006);
    [[1.78, 0.05], [1.6, 0.07], [1.4, 0.07], [1.2, 0.07], [0.98, 0.08], [0.76, 0.05], [0.6, 0.05]].forEach(([q, h], i) => { a.box([-x + 0.018, q, 0.8], [0.012, h, 0.07], M.slot, 0.004); if (i % 2) a.box([-x + 0.018, q, 0.97], [0.012, h * 0.8, 0.05], M.slot, 0.004); });
    const COVERS = -0.42, COVER = 0.195, flat = lay.gpu === 'horizontal'; // the first cover, and from one to the next; a card on the board has the first two
    for (let i = flat ? 2 : 0; i < 7; i++) a.box([-x + 0.03, COVERS - i * COVER, 0.32], [0.015, 0.082, 0.6], M.inner, 0.006);

    // the power supply
    const ps = [-x + 0.7, -y + 0.42, 0];
    a.box(ps, [0.64, 0.38, 0.74], M.plastic, 0.03);
    a.box([ps[0] + 0.1, ps[1], -0.745], [0.42, 0.2, 0.006], M.heatsink, 0.004); a.box([ps[0] + 0.1, ps[1] - 0.12, -0.752], [0.42, 0.012, 0.004], M.line, 0.002);
    for (let i = 0; i < 9; i++) for (let j = 0; j < 4; j++) a.ring([-x + 0.055, ps[1] - 0.24 + j * 0.16, -0.62 + i * 0.105], Z, Y, [-1, 0, 0], 0, 0.04, M.slot, 6);
    a.box([-x + 0.05, ps[1], 0.55], [0.012, 0.16, 0.11], M.slot, 0.004);
    for (let i = 0; i < 4; i++) a.box([ps[0] + 0.645, ps[1] - 0.02, -0.45 + i * 0.3], [0.012, 0.09, 0.1], M.slot, 0.004);

    // the tray the board stands on, with the holes the cables come through
    const tz = z - 0.17;
    a.box([-0.72, 0.36, tz], [1.72, y - 0.42, 0.02], M.inner, 0.008);
    for (const q of [1.45, 0.45, -0.6]) { a.box([0.79, q, tz - 0.02], [0.1, 0.3, 0.012], M.rubber, 0.01); a.box([0.79, q, tz - 0.032], [0.055, 0.255, 0.004], M.slot, 0.002); }
    for (const q of [0.15, -0.65]) { a.box([-0.9, q, tz + 0.07], [0.42, 0.3, 0.035], M.heatsink, 0.012); a.box([-0.9, q, tz + 0.107], [0.3, 0.12, 0.003], M.plastic, 0.001); }
    [0, 0.09, 0.18].forEach((o) => a.cable([[-1.2 + o, -1.9, tz + 0.08], [0.2 + o, -1.3, tz + 0.09], [0.5 + o, 0.2, tz + 0.09], [0.55 + o, 1.6, tz + 0.08]], 0.032, M.cable));

    a.box([-0.6, 1.1, tz + 0.023], [0.5, 0.45, 0.004], M.slot, 0.002); a.box([-0.6, 1.1, tz + 0.03], [0.24, 0.24, 0.012], M.heatsink, 0.01); // the opening behind the processor
    for (const q of [-1.2, 0.1, 1.2]) a.box([0.55 - (q < -1 ? 0.35 : 0), q, tz + 0.1], [0.2, 0.025, 0.045], M.rubber, 0.01);
    for (const [px, py] of [[-2.2, 2.2], [-2.2, 0.4], [-2.2, -1.5], [0.8, 2.2], [0.8, -1.5]]) a.rod([px, py, tz], [px, py, tz + 0.04], 0.04, M.nickel, 14);
    [0, 0.1, 0.2].forEach((o) => a.cable([[-1.12, -2.1 + o * 0.6, 0.1 + o], [-0.8, -2.05 + o * 0.6, 0.25 + o], [-0.6 + o, -2, tz - 0.1], [-0.5 + o, -1.75, tz + 0.03]], 0.035, M.cable));

    // the motherboard
    const bz = tz - 0.1, face = bz - 0.02, bx = -0.86, by = 0.36;
    a.box([bx, by, bz], [1.4, 1.52, 0.02], M.pcb, 0.006);
    const on = (px, py, hx, hy, d, m, e = 0.012, lift = 0) => a.box([px, py, face - lift - d / 2], [hx, hy, d / 2], m, e);
    const cpu = at(cs.cpu);
    // the cover of the rear sockets, the blocks that cool the power stages
    on(-2.08, 1.15, 0.17, 0.68, 0.42, M.shroud, 0.05); on(-2.08, 1.15, 0.012, 0.5, 0.004, M.line, 0.002, 0.42);
    on(-1.62, cpu[1], 0.16, 0.5, 0.3, M.heatsink, 0.03); on(cpu[0] - 0.12, 1.66, 0.62, 0.13, 0.28, M.heatsink, 0.03);
    for (let i = 0; i < 8; i++) on(-1.62, cpu[1] - 0.42 + i * 0.12, 0.165, 0.016, 0.02, M.slot, 0.002, 0.295);
    for (let i = 0; i < 9; i++) on(cpu[0] - 0.64 + i * 0.13, 1.66, 0.016, 0.135, 0.02, M.slot, 0.002, 0.275);
    // the socket, the memory, the big connector
    on(cpu[0], cpu[1], 0.27, 0.27, 0.06, M.nickel, 0.01); on(cpu[0], cpu[1], 0.2, 0.2, 0.03, M.heatsink, 0.01, 0.06);
    const ram = [0.62, 0.735, 0.85, 0.965].map((o) => cpu[0] + o);
    ram.forEach((q, i) => {
      on(q, cpu[1] - 0.02, 0.03, 0.62, 0.07, M.slot, 0.006); for (const s of [-1, 1]) on(q, cpu[1] - 0.02 + s * 0.63, 0.032, 0.03, 0.11, M.plastic, 0.006);
      if (i % 2) { on(q, cpu[1] - 0.02, 0.034, 0.585, 0.3, M.heatsink, 0.012, 0.05); on(q, cpu[1] - 0.02, 0.026, 0.56, 0.03, M.line, 0.008, 0.35); }
    });
    on(0.44, 0.72, 0.05, 0.3, 0.12, M.slot, 0.01);
    [-0.2, -0.1, 0, 0.1, 0.2].forEach((o) => a.cable([[0.44, 0.72 + o, face - 0.1], [0.5, 0.72 + o, face - 0.3], [0.68, 0.6 + o * 0.9, face - 0.24], [0.79, 0.47 + o * 0.9, tz - 0.01]], 0.03, M.cable));
    // the slots, the drives under their covers, the chipset, the small parts
    for (const [i, m] of [[0, M.heatsink], [2, M.slot], [3, M.slot]]) on(-0.95, COVERS - i * COVER, 0.62, 0.035, 0.11, m, 0.01);
    on(-0.85, -0.05, 0.62, 0.17, 0.09, M.shroud, 0.02); on(-0.95, COVERS - COVER, 0.55, 0.11, 0.09, M.shroud, 0.02); on(0.12, -0.55, 0.34, 0.36, 0.13, M.shroud, 0.03);
    on(0.12, -0.55, 0.2, 0.01, 0.003, M.line, 0.001, 0.13);
    let seed = 7; const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
    for (let i = 0; i < 90; i++) { const px = -2.15 + rnd() * 2.6, py = -1.08 + rnd() * 2.8, big = rnd(); on(px, py, 0.012 + big * 0.03, 0.012 + rnd() * 0.03, 0.015 + big * 0.015, rnd() < 0.3 ? M.nickel : M.chip, 0.003); }
    for (let i = 0; i < 14; i++) { const px = -1.36 + (i % 7) * 0.09, py = i < 7 ? 1.42 : 0.36; a.rod([px, py, face], [px, py, face - 0.1], 0.032, i % 3 ? M.plastic : M.nickel, 12); }
    for (const px of [-2.18, -0.86, 0.46]) for (const py of [-1.08, 0.36, 1.8]) a.rod([px, py, face], [px, py, face - 0.02], 0.035, M.nickel, 14);
    for (let i = 0; i < 4; i++) on(0.42, -0.5 - i * 0.15, 0.06, 0.055, 0.08, M.slot, 0.01);

    // the radiators of the liquid cooler, inside the fans that are on it: a finned core between two tanks, in a frame
    for (const r of lay.rads) {
      const T = 0.11, half = r.len / 2, ax = [r.u, r.v, r.n], put = (u, v, n) => add(r.c, add(add(mul(r.u, u), mul(r.v, v)), mul(r.n, n)));
      a.box(r.c, [half - 0.1, 0.47, T * 0.72], M.slot, 0.005, ax);
      for (const s of [-1, 1]) { a.box(put(0, s * 0.5, 0), [half, 0.035, T], M.plastic, 0.012, ax); a.box(put(s * (half - 0.06), 0, 0), [0.1, 0.5, T], M.plastic, 0.03, ax); }
      for (let i = 0; i < 9; i++) a.box(put(0, -0.42 + i * 0.105, 0), [half - 0.15, 0.011, T * 0.9], M.heatsink, 0.004, ax);
      const fins = Math.round(r.len * 26);
      for (let i = 0; i < fins; i++) a.box(put(-half + 0.18 + (i * (r.len - 0.36)) / (fins - 1), 0, 0), [0.004, 0.46, T * 0.82], M.fin, 0.001, ax);
    }

    // the processor's cooler: a tower of thin plates on four pipes, with its own fan on the front side, or a pump when there is a liquid loop
    if (lay.pump) {
      const c = [cpu[0], cpu[1]], top = face - 0.52;
      a.rod([...c, face - 0.08], [...c, top], 0.36, M.plastic, 48); a.ring([...c, top - 0.002], X, Y, [0, 0, -1], 0.3, 0.335, M.line, 56); a.ring([...c, top - 0.003], X, Y, [0, 0, -1], 0, 0.29, M.chip, 48);
      // the hoses go to the front end of the longest radiator (the near one when it stands up), or out at the top when nobody said where it is
      const rad = [...lay.rads].sort((p, q) => q.len - p.len)[0], mid = [c[0], c[1], face - 0.3];
      const ends = rad && [-1, 1].map((s) => add(rad.c, mul(rad.u, s * (rad.len / 2 - 0.06)))).sort((p, q) => (Math.abs(rad.u[0]) > 0.5 ? q[0] - p[0] : dist3(p, mid) - dist3(q, mid))), way = rad && ends[0][0] < c[0] ? -1 : 1; // the side of the pump they leave by
      if (rad) [0.13, -0.13].forEach((o) => {
        const port = add(add(ends[0], mul(rad.v, o * 1.6)), mul(rad.n, 0.1)), out = add(port, mul(rad.n, 0.34)), from = [c[0] + way * 0.45, c[1] + o, mid[2]];
        a.rod([c[0] + way * 0.3, from[1], from[2]], [c[0] + way * 0.47, from[1], from[2]], 0.07, M.nickel, 18); a.rod(port, add(port, mul(rad.n, 0.12)), 0.07, M.nickel, 18);
        a.cable([from, [from[0] + way * 0.3, from[1] + 0.02, from[2] - 0.16], [(from[0] + way * 0.3 + out[0]) / 2, (from[1] + out[1]) / 2, Math.min(from[2], out[2]) - 0.22], out, add(port, mul(rad.n, 0.1))], 0.062, M.cable, 14);
      });
      else [0.13, -0.13].forEach((o) => { a.rod([c[0] + 0.3, c[1] + o, face - 0.3], [c[0] + 0.47, c[1] + o, face - 0.3], 0.07, M.nickel, 18); a.cable([[c[0] + 0.45, c[1] + o, face - 0.3], [c[0] + 0.85, c[1] + o + 0.05, face - 0.62], [c[0] + 1.35, c[1] + 0.5 + o, face - 0.7], [c[0] + 1.75, 1.95 + o, face - 0.5], [c[0] + 1.95 + o, y - 0.3, face - 0.45]], 0.062, M.cable, 14); });
    } else {
      const z0 = face - 0.4, z1 = face - 1.3, hx = 0.24, hy = 0.54;
      for (let i = 0; i < 30; i++) a.box([cpu[0], cpu[1], z0 + ((z1 - z0) * i) / 29], [hx, hy, 0.005], M.fin, 0.002);
      a.box([cpu[0], cpu[1], z1 - 0.03], [hx + 0.01, hy + 0.01, 0.018], M.shroud, 0.012); a.box([cpu[0], cpu[1], z1 - 0.05], [0.006, hy * 0.7, 0.003], M.line, 0.001);
      for (const px of [-0.12, 0.12]) for (const py of [-0.36, -0.2, 0.2, 0.36]) { a.rod([cpu[0] + px, cpu[1] + py, face - 0.1], [cpu[0] + px, cpu[1] + py, z1 - 0.056], 0.028, M.nickel, 14); }
      a.box([cpu[0], cpu[1], face - 0.14], [0.22, 0.42, 0.05], M.nickel, 0.015);
      a.place(FAN, [cpu[0] + hx + 0.115, cpu[1], (z0 + z1) / 2], Y, Z, [-1, 0, 0], 0.47, [0.012, 0.013, 0.016]);
    }

    // the graphics card: flat on the board with its fans down, or upright behind the window
    if (flat || lay.gpu === 'vertical') {
      const card = new Mesh(), n = lay.gpuFans, STEP = 0.89, L = Math.max(0.7, (n * STEP) / 2 + 0.03), B = 0.56, T = 0.17; // along x, away from the board (+y here), the fans at -z
      card.box([0, 0, 0.02], [L, B, T * 0.62], M.slot, 0.02);
      const fins = Math.round(L * 56);
      for (let i = 0; i < fins; i++) card.box([-L + 0.05 + i * ((2 * L - 0.1) / (fins - 1)), 0, 0.02], [0.004, B + 0.006, T * 0.6], M.fin, 0.001);
      card.box([0, 0, T + 0.005], [L + 0.01, B + 0.015, 0.018], M.heatsink, 0.012); // the plate at the back
      for (let i = 0; i < 6; i++) card.box([L - 0.64 + i * 0.09, 0, T + 0.024], [0.018, 0.34, 0.003], M.slot, 0.001);
      for (const s of [-1, 1]) card.box([0, s * (B - 0.02), -T + 0.03], [L + 0.01, 0.05, 0.09], M.shroud, 0.035);
      for (const s of [-1, 1]) card.box([s * (n * STEP / 4 + L / 2 - 0.01), 0, -T + 0.03], [(L - n * STEP / 2) / 2 + 0.03, B, 0.09], M.shroud, 0.03);
      for (let i = 1; i < n; i++) card.box([(i - n / 2) * STEP, 0, -T + 0.03], [0.035, B, 0.09], M.shroud, 0.03);
      for (let i = 0; i < n; i++) {
        const o = (i - (n - 1) / 2) * STEP;
        card.place(CARDFAN, [o, 0, -T + 0.02], X, Y, Z, 0.405, [0, 0, 0]);
        for (const sx of [-1, 1]) for (const sy of [-1, 1]) card.tri([o + sx * 0.44, sy * B, -T - 0.05], [o + sx * 0.44, sy * 0.2, -T - 0.05], [o + sx * 0.12, sy * B, -T - 0.05], [0, 0, -1], [0, 0, -1], [0, 0, -1], M.shroud);
      }
      card.box([-0.15 * L, B + 0.036, -0.02], [0.45 * L, 0.004, 0.014], M.line, 0.002);
      // the bracket takes the place of the first two covers: the screens' sockets on the board's own slot, the way out for the warm air on the other
      const out = -L - 0.066, mid = flat ? -0.12 : 0;
      card.box([out, mid, 0], [0.012, 0.6, COVER / 2 + 0.082], M.nickel, 0.005);
      [-0.39, -0.15, 0.09, 0.34].forEach((q, i) => { const w = i < 3 ? 0.088 : 0.08; card.box([out - 0.014, mid + q, COVER / 2], [0.006, w, 0.038], M.heatsink, 0.004); card.box([out - 0.019, mid + q, COVER / 2], [0.004, w - 0.016, 0.022], M.slot, 0.002); card.box([out - 0.022, mid + q, COVER / 2], [0.003, w - 0.034, 0.006], M.plastic, 0.001); });
      for (let i = 0; i < 21; i++) card.box([out - 0.012, mid - 0.45 + i * 0.045, -COVER / 2], [0.003, 0.013, 0.056], M.slot, 0.001);
      const gx = -x + L + 0.06, o = flat ? [gx, COVERS - COVER / 2, face - 0.15 - B] : [gx, -0.98, -z + 0.5];
      if (flat) { card.box([-0.95 - gx, -B - 0.06, COVER / 2], [0.56, 0.07, 0.012], M.pcb, 0.004); a.place(card, o, X, [0, 0, -1], Y, 1, [0, 0, 0]); }
      else { a.place(card, o, X, Y, Z, 1, [0, 0, 0]); a.box([gx, -1.62, -z + 0.62], [L * 0.8, 0.03, 0.2], M.rail, 0.01); a.box([gx - 0.37 * L, -1.3, 0.1], [0.36, 0.012, 0.75], M.cable, 0.004); }
      const px = o[0] + 0.55 * L, e = flat ? [px, o[1], o[2] - B] : [px, o[1] + B, o[2]];
      a.box(add(e, flat ? [0, 0, -0.03] : [0, 0.03, 0]), [0.11, 0.05, 0.05], M.slot, 0.01);
      [-0.075, -0.025, 0.025, 0.075].forEach((q) => a.cable(flat
        ? [[e[0] + q, e[1], e[2] - 0.05], [e[0] + q + 0.06, e[1] - 0.02, e[2] - 0.2], [0.55 + q, e[1] - 0.04, e[2] + 0.02], [0.79 + q * 0.5, -0.62, tz - 0.02]]
        : [[e[0] + q, e[1] + 0.05, e[2]], [e[0] + q + 0.05, e[1] + 0.25, e[2] + 0.08], [0.6 + q, -0.3, 0.2], [0.79 + q * 0.5, -0.55, tz - 0.02]], 0.027, M.cable));
    }
    return a;
  }

  // ---------- the programs
  const HEAD = '#version 300 es\nprecision highp float;precision highp sampler2D;precision highp sampler2DShadow;\n';
  const VERT = HEAD + `layout(location=0) in vec3 p;layout(location=1) in vec3 n;layout(location=2) in vec3 c;layout(location=3) in vec3 m;
uniform mat4 V,S;uniform vec3 flip;uniform float lift;out vec3 P,N,C,K;out vec4 Q;
void main(){P=p*flip+vec3(0.,lift,0.);N=n*flip;C=c;K=m;Q=S*vec4(P,1.);gl_Position=V*vec4(P,1.);}`;
  const LIGHT = `uniform vec3 eye,sun,side,rear;uniform sampler2DShadow map;
float box(vec3 d,vec3 l,float w,float soft){return smoothstep(w-soft,w+soft,dot(d,l));}
vec3 studio(vec3 d,float r){float s=.05+r*.5;
 vec3 e=mix(vec3(.022,.022,.025),vec3(.13,.132,.145),smoothstep(-.5,1.,d.y));
 e+=vec3(2.6,2.6,2.7)*box(d,normalize(vec3(sun.x*.4,1.,sun.z*.4)),.86,s)*(1.-.55*r);
 e+=vec3(1.5,1.55,1.75)*box(d,side,.90,s)*(1.-.5*r);e+=vec3(1.1,1.15,1.35)*box(d,rear,.90,s)*(1.-.5*r);return e;}
float shade(vec4 q,vec3 n){vec3 s=q.xyz/q.w*.5+.5;if(s.z>1.||any(lessThan(s.xy,vec2(0.)))||any(greaterThan(s.xy,vec2(1.))))return 1.;
 float b=.0009+.0016*(1.-abs(dot(n,sun))),a=0.;for(int i=-2;i<=2;i++)for(int j=-2;j<=2;j++)a+=texture(map,vec3(s.xy+vec2(i,j)*.00075,s.z-b));return a/25.;}
vec3 film(vec3 x){x=(x*(2.51*x+.03))/(x*(2.43*x+.59)+.14);return pow(clamp(x,0.,1.),vec3(1./2.2));}\n`;
  const SOLID = HEAD + `in vec3 P,N,C,K;in vec4 Q;out vec4 o;` + LIGHT + `uniform sampler2D depth;uniform vec4 lens;uniform float fade,ground;
float far(vec2 u){float z=texture(depth,u).r*2.-1.;return lens.w/(z-lens.z);}
float crowd(vec3 n){vec2 px=1./vec2(textureSize(depth,0));vec2 u=gl_FragCoord.xy*px;float z=-lens.w/(gl_FragCoord.z*2.-1.-lens.z);
 float t=6.2832*fract(52.9829*fract(dot(gl_FragCoord.xy,vec2(.06711,.00584)))),a=0.;
 for(int i=0;i<20;i++){float f=(float(i)+.5)/20.,r=.42*sqrt(f)*lens.y/z;vec2 d=vec2(cos(t),sin(t))*r;d.x*=px.x/px.y;t+=2.3999;
  float g=z+far(u+d);a+=smoothstep(.015,.07,g)*(1.-smoothstep(.35,.9,g));}return 1.-.85*a/20.;}
vec3 lamp(vec3 l,vec3 n,vec3 v,vec3 alb,vec3 f0,float r){vec3 h=normalize(l+v);float nl=max(dot(n,l),0.),nh=max(dot(n,h),0.),nv=max(dot(n,v),.02),a=r*r,a2=a*a,d=nh*nh*(a2-1.)+1.;
 float D=a2/(3.1416*d*d),k=(r+1.)*(r+1.)/8.,G=1./((nl*(1.-k)+k)*(nv*(1.-k)+k)*4.);vec3 F=f0+(1.-f0)*pow(1.-max(dot(h,v),0.),5.);return(alb/3.1416+D*G*F)*nl;}
void main(){vec3 v=normalize(eye-P),n=normalize(N);if(dot(n,v)<0.)n=-n;
 if(K.z>.01){o=vec4(pow(C*min(K.z,1.)*(.8+.2*max(dot(n,v),0.)),vec3(1./2.2))*fade,1.);return;}
 float r=K.x,ao=fade<1.?1.:crowd(n);vec3 alb=C*(1.-K.y),f0=mix(vec3(.04),C,K.y);
 vec3 up=mix(vec3(.12,.12,.13),vec3(.52,.525,.56),n.y*.5+.5);
 vec3 c=alb*up*1.5*ao;vec3 rf=reflect(-v,n);float nv=max(dot(n,v),0.);vec3 F=f0+(max(vec3(1.-r),f0)-f0)*pow(1.-nv,5.);
 c+=studio(rf,r)*F*mix(ao,1.,.15);
 c+=lamp(sun,n,v,alb,f0,r)*vec3(8.6,8.5,8.2)*shade(Q,n)+lamp(side,n,v,alb,f0,r)*vec3(1.7,1.8,2.1)*ao+lamp(rear,n,v,alb,f0,r)*vec3(1.8,1.9,2.2)*ao;
 c+=(alb*.7+F*.08)*max(dot(n,v),0.)*ao;
 float k=fade<1.?fade*exp(-(ground-P.y)*.9):1.;o=vec4(film(c*1.15)*k,1.);}`;
  const FLOOR = HEAD + `in vec3 P,N,C,K;in vec4 Q;out vec4 o;` + LIGHT + `uniform vec3 base;
void main(){float d=length(P.xz*vec2(.82,1.15)),g=exp(-d*d*.055);vec3 c=mix(base,base+vec3(.105,.107,.118),g*mix(.12,1.,shade(Q,vec3(0.,1.,0.))));
 float w=smoothstep(1.3,.55,abs(P.x)/2.5)*smoothstep(1.5,.6,abs(P.z)/1.2);c=mix(c,base*.45,w*.75);o=vec4(c,mix(.80,1.,smoothstep(1.,5.5,d)));}`;
  // the panels: glass, or a steel sheet with round holes, whose edges are softened to the size of a pixel
  const PANEL = HEAD + `in vec3 P,N,C,K;in vec4 Q;out vec4 o;` + LIGHT + `uniform float kind;
void main(){vec3 v=normalize(eye-P),n=normalize(N);if(dot(n,v)<0.)n=-n;float nv=max(dot(n,v),0.),f=.04+.96*pow(1.-nv,5.);vec3 e=studio(reflect(-v,n),.03);
 if(kind<.5){vec3 c=film(e*(f*.9+.02));float a=clamp(.13+f*.6+dot(c,vec3(.33))*.8,0.,.9);o=vec4(mix(vec3(.05,.053,.066),c+.02,.75),a);return;}
 vec3 l=film(vec3(.022,.023,.028)*(1.2+4.*max(dot(n,sun),0.))+e*(.035+f*.12));
 if(kind>1.5){o=vec4(l+.03,.10);return;}
 vec2 u=C.xy/.062;u.x*=.8660;float col=floor(u.x/.75);u.y+=mod(col,2.)*.5;vec2 g=vec2((fract(u.x/.75)-.5)*.866,fract(u.y)-.5);float w=max(fwidth(C.x),fwidth(C.y))/.062;
 float hole=1.-smoothstep(.42-w*.7,.42+w*.7,length(g));hole=mix(hole,.62,smoothstep(.45,1.1,w));float rim=max(step(K.x-.09,abs(C.x)),step(K.y-.09,abs(C.y)));o=vec4(l,1.-hole*(1.-rim));}`;
  const FLAT = HEAD + `layout(location=0) in vec3 p;layout(location=1) in vec4 c;uniform mat4 V;uniform vec3 flip;out vec4 C;void main(){C=c;gl_Position=V*vec4(p*flip,1.);}`;
  const FLATF = HEAD + `in vec4 C;uniform float k;out vec4 o;void main(){o=vec4(C.rgb,C.a*k);}`;
  const SHADOW = 2048;

  let gx = null; // the hidden canvas, its programs and the last case built
  function graphics() {
    if (gx && !gx.gl.isContextLost()) return gx;
    const canvas = document.createElement('canvas'), gl = canvas.getContext('webgl2', { antialias: true, alpha: false, preserveDrawingBuffer: true });
    if (!gl) return null;
    const program = (vs, fs) => {
      const pr = gl.createProgram();
      for (const [t, s] of [[gl.VERTEX_SHADER, vs], [gl.FRAGMENT_SHADER, fs]]) { const q = gl.createShader(t); gl.shaderSource(q, s); gl.compileShader(q); if (!gl.getShaderParameter(q, gl.COMPILE_STATUS)) console.error(gl.getShaderInfoLog(q)); gl.attachShader(pr, q); }
      gl.linkProgram(pr);
      const u = {};
      for (let i = 0; i < gl.getProgramParameter(pr, gl.ACTIVE_UNIFORMS); i++) { const nm = gl.getActiveUniform(pr, i).name; u[nm] = gl.getUniformLocation(pr, nm); }
      return { pr, u };
    };
    const target = () => { const tex = gl.createTexture(), fb = gl.createFramebuffer(); return { tex, fb, w: 0, h: 0 }; };
    gx = { canvas, gl, solid: program(VERT, SOLID), floor: program(VERT, FLOOR), panel: program(VERT, PANEL), depth: program(VERT, HEAD + 'void main(){}'), flat: program(FLAT, FLATF), sun: target(), cam: target(), meshes: new Map() };
    return gx;
  }
  const size = (g, t, w, h, compare) => {
    const { gl } = g;
    if (t.w === w && t.h === h) return;
    t.w = w; t.h = h;
    gl.bindTexture(gl.TEXTURE_2D, t.tex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.DEPTH_COMPONENT24, w, h, 0, gl.DEPTH_COMPONENT, gl.UNSIGNED_INT, null);
    const f = compare ? gl.LINEAR : gl.NEAREST;
    for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, f], [gl.TEXTURE_MAG_FILTER, f], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, k, v);
    if (compare) gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_COMPARE_MODE, gl.COMPARE_REF_TO_TEXTURE);
    gl.bindFramebuffer(gl.FRAMEBUFFER, t.fb);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.TEXTURE_2D, t.tex, 0);
    gl.drawBuffers([gl.NONE]); gl.readBuffer(gl.NONE);
  };
  // the triangles of a part, sent to the graphics card once and kept under a name until they change
  const upload = (g, name, key, make, parts = [3, 3, 3, 3]) => {
    const { gl } = g;
    let m = g.meshes.get(name);
    if (m && m.key === key) return m;
    if (!m) { m = { vao: gl.createVertexArray(), buf: gl.createBuffer() }; g.meshes.set(name, m); }
    const data = new Float32Array(make()), stride = parts.reduce((s, n) => s + n, 0);
    m.key = key; m.count = data.length / stride;
    gl.bindVertexArray(m.vao); gl.bindBuffer(gl.ARRAY_BUFFER, m.buf); gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
    let off = 0;
    parts.forEach((n, i) => { gl.enableVertexAttribArray(i); gl.vertexAttribPointer(i, n, gl.FLOAT, false, stride * 4, off * 4); off += n; });
    return m;
  };

  const times = (a, b) => { const o = new Array(16).fill(0); for (let i = 0; i < 4; i++) for (let j = 0; j < 4; j++) for (let k = 0; k < 4; k++) o[j * 4 + i] += a[k * 4 + i] * b[j * 4 + k]; return o; };
  const lookAt = (eye, to) => { const f = unit3(sub(to, eye)), r = unit3(cross(f, Y)), up = cross(r, f); return { r, up, f, m: [r[0], up[0], -f[0], 0, r[1], up[1], -f[1], 0, r[2], up[2], -f[2], 0, -dot(r, eye), -dot(up, eye), dot(f, eye), 1] }; };

  // draws the case on `canvas`, from where the mouse has turned it; `ui` is { drag, hover }, and `placed` maps a place to the fan in it
  function view3(canvas, overlay, cs, lay, headers, placed, ui) {
    const g = graphics(), out = canvas.getContext('2d'), octx = overlay.getContext('2d');
    canvas.hits = [];
    if (!g) return { render() { octx.fillStyle = '#a1a7b3'; octx.font = '14px "Geist", sans-serif'; octx.fillText('This window cannot draw in 3D (WebGL is off).', 20, 30); }, nearest: () => undefined };
    const { gl } = g, [D, H, W] = cs.dims, fx = lay.frontRight ? -1 : 1, flip = [fx, 1, 1];
    const local = (sl) => [(0.5 - sl.x) * D, (sl.y - 0.5) * H, (sl.z - 0.5) * W], along = (d) => [-d[0], d[1], d[2]];
    const seen = (p) => [p[0] * fx, p[1], p[2]];
    // the fans on the AIO that are side by side share one radiator, just inside them
    const rads = [];
    for (const sl of cs.slots.filter((q) => (placed.has(q.id) ? placed.get(q.id).p.aio : !!lay.radiator && q.id[0] === lay.radiator[0]))) {
      const c = local(sl), r = rads.find((q) => q.face === sl.face && dist3(q.last, c) < 1.4);
      if (r) { r.last = c; continue; }
      rads.push({ face: sl.face, first: c, last: c, n: along(sl.dir) });
    }
    for (const r of rads) {
      const d = sub(r.last, r.first), long = Math.hypot(...d);
      r.u = long > 0.1 ? unit3(d) : unit3(cross(r.n, r.face === 'top' || r.face === 'bottom' ? Z : Math.abs(r.n[0]) > 0.5 ? Z : X)); r.v = cross(r.n, r.u);
      r.len = long + 1.24; r.c = add(mul(add(r.first, r.last), 0.5), mul(r.n, 0.22));
    }
    const pump = rads.length > 0 || state.fans.some((f) => f.pump), tint = (hd) => hex(TINTS[headers.indexOf(hd) % TINTS.length]);
    const fans = cs.slots.filter((s) => placed.has(s.id)).map((s) => ({ s, c: local(s), n: along(s.dir), flow: placed.get(s.id).p.flow === 'intake' ? 1 : -1, tint: tint(placed.get(s.id).header) }));

    // a PC without a graphics chip draws slowly: while the case turns it draws fewer pixels, then a sharp picture once it stops
    let last = 0, sharp = 0;
    const render = () => {
      const start = performance.now(), quick = g.slow && start - last < 400;
      clearTimeout(sharp);
      if (quick) sharp = setTimeout(() => { last = 0; render(); }, 250);
      const dpr = window.devicePixelRatio || 1, w = canvas.clientWidth, h = canvas.clientHeight, cw = Math.round(w * dpr), ch = Math.round(h * dpr);
      if (!cw || !ch) return;
      const fine = quick ? 0.4 / dpr : 1, pw = Math.round(cw * fine), ph = Math.round(ch * fine);
      for (const [c, i, j] of [[canvas, cw, ch], [overlay, cw, ch], [g.canvas, pw, ph]]) if (c.width !== i || c.height !== j) { c.width = i; c.height = j; }
      const dist = Math.max(D, H, W) * 2.8 * Math.max(1, 1.25 / (w / h)), fov = 0.52, t = 1 / Math.tan(fov / 2), near = dist * 0.4, far = dist * 2.2;
      const eye = [dist * Math.cos(view.pitch) * Math.sin(view.yaw), dist * Math.sin(view.pitch), -dist * Math.cos(view.pitch) * Math.cos(view.yaw)];
      const cam = lookAt(eye, [0, 0, 0]), proj = [t / (w / h), 0, 0, 0, 0, t, 0, 0, w > 800 ? -0.13 : 0, 0, (far + near) / (near - far), -1, 0, 0, (2 * far * near) / (near - far), 0];
      const mvp = times(proj, cam.m);
      const toScreen = (p) => { const q = [0, 1, 3].map((i) => mvp[i] * p[0] + mvp[4 + i] * p[1] + mvp[8 + i] * p[2] + mvp[12 + i]); return [(q[0] / q[2] * 0.5 + 0.5) * w, (1 - (q[1] / q[2] * 0.5 + 0.5)) * h]; };

      // the lamps follow the eye round the case, so that the side one looks at is always lit
      const back = unit3([-cam.f[0], 0, -cam.f[2]]), turn = (r, u, b) => unit3(add(add(mul(cam.r, r), mul(Y, u)), mul(back, b)));
      const sun = turn(-0.62, 0.95, 0.75), side = turn(0.95, 0.3, 0.35), rear = turn(-0.6, 0.45, -0.9);
      const sunCam = lookAt(mul(sun, 12), [0, -0.3, 0]), k = 1 / 5.2, sunM = times([k, 0, 0, 0, 0, k, 0, 0, 0, 0, -2 / 23, 0, 0, 0, -1.02, 1], sunCam.m);

      const parts = upload(g, 'parts', JSON.stringify([cs.dims, cs.cpu, lay.gpu, cs.gpuFans, pump, rads]), () => build(cs, { gpu: lay.gpu, gpuFans: cs.gpuFans, pump, rads }).v);
      const spin = upload(g, 'fans', JSON.stringify(fans.map((f) => [f.s.id, f.c, f.n, f.flow, f.tint])), () => { const a = new Mesh(); for (const f of fans) { const n = mul(f.n, f.flow), [u, v] = across(n); a.place(FAN, f.c, u, v, n, FAN_R, f.tint); } return a.v; });
      const solids = [parts, spin].filter((m) => m.count);
      // the outer steel sheet hides the tray from the light only when one looks at the window side
      const use = (p, extra = {}) => {
        gl.useProgram(p.pr);
        const set = { V: mvp, S: sunM, flip, lift: 0, eye, sun, side, rear, ...extra };
        for (const [n, v] of Object.entries(set)) { const l = p.u[n]; if (!l) continue; if (Array.isArray(v)) (v.length === 16 ? gl.uniformMatrix4fv(l, false, v) : v.length === 4 ? gl.uniform4fv(l, v) : gl.uniform3fv(l, v)); else gl.uniform1f(l, v); }
        if (p.u.map) gl.uniform1i(p.u.map, 0);
        if (p.u.depth) gl.uniform1i(p.u.depth, 1);
      };
      const draw = (m) => { gl.bindVertexArray(m.vao); gl.drawArrays(gl.TRIANGLES, 0, m.count); };
      gl.disable(gl.BLEND); gl.enable(gl.DEPTH_TEST); gl.depthFunc(gl.LEQUAL); gl.depthMask(true); gl.clearDepth(1);

      // what the key light sees, then what the eye sees, as depths alone
      gl.activeTexture(gl.TEXTURE0); size(g, g.sun, SHADOW, SHADOW, true); gl.activeTexture(gl.TEXTURE1); size(g, g.cam, pw, ph, false);
      gl.bindTexture(gl.TEXTURE_2D, null); gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, null);
      gl.bindFramebuffer(gl.FRAMEBUFFER, g.sun.fb); gl.viewport(0, 0, SHADOW, SHADOW); gl.clear(gl.DEPTH_BUFFER_BIT); use(g.depth, { V: sunM }); solids.forEach(draw);
      gl.bindFramebuffer(gl.FRAMEBUFFER, g.cam.fb); gl.viewport(0, 0, pw, ph); gl.clear(gl.DEPTH_BUFFER_BIT); use(g.depth); solids.forEach(draw);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, g.sun.tex); gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_2D, g.cam.tex);

      const css = (n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim();
      const ground = [1, 3, 5].map((i) => parseInt(css('--ground').slice(i, i + 2), 16) / 255), gy = -H / 2 - 0.225;
      gl.clearColor(...ground, 1); gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      const lens = [0, t * 0.5, proj[10] * -1, proj[14]];
      const solid = { lens, fade: 1, ground: gy };
      // the floor, with the case mirrored in it
      if (eye[1] > gy + 0.2) {
        use(g.solid, { ...solid, flip: [fx, -1, 1], lift: 2 * gy, fade: 0.55 }); solids.forEach(draw);
        gl.enable(gl.BLEND); gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA); gl.disable(gl.DEPTH_TEST);
        use(g.floor, { flip: [1, 1, 1], base: ground }); draw(upload(g, 'floor', 'floor', () => { const a = new Mesh(); a.quad([-14, gy, -14], [14, gy, -14], [14, gy, 14], [-14, gy, 14], Y, M.steel); return a.v; }));
        gl.enable(gl.DEPTH_TEST); gl.disable(gl.BLEND); gl.clear(gl.DEPTH_BUFFER_BIT);
      }
      use(g.solid, solid); solids.forEach(draw);

      // the panels and the places, from the farthest to the nearest
      gl.enable(gl.BLEND); gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA); gl.depthMask(false);
      const pane = (name, c, u, v, hu, hv, kind) => {
        const n = cross(u, v);
        return { p: seen(c), draw() {
          use(g.panel, { kind }); draw(upload(g, 'pane-' + name, JSON.stringify([c, hu, hv]), () => { const a = new Mesh(), q = (i, j) => a.p(add(c, add(mul(u, i * hu), mul(v, j * hv))), n, { c: [i * hu, j * hv, 0], rough: hu, metal: hv, glow: 0 }); q(-1, -1); q(1, -1); q(1, 1); q(-1, -1); q(1, 1); q(-1, 1); return a.v; }));
        } };
      };
      const x = D / 2, y = H / 2, z = W / 2, sideFans = cs.slots.some((s) => s.face === 'left'), GLASS = 0, MESH = 1, GHOST = 2;
      const seeThrough = [
        pane('front', [x, 0, 0], Z, Y, z - 0.02, y - 0.02, MESH), pane('top', [0, y + 0.005, 0], X, Z, x - 0.02, z - 0.02, MESH), pane('rear', [-x, 1.12, -0.31], Z, Y, 0.86, 1.43, MESH),
        pane('left', [0, 0, -z - 0.01], X, Y, x, y, sideFans ? MESH : GLASS), pane('right', [0, 0, z + 0.01], X, Y, x, y, cs.slots.some((s) => s.face === 'right') ? MESH : GHOST),
      ];
      const hits = [], ember = hex(css('--ember')).map((v) => Math.pow(v, 1 / 2.2)), grey = [0.72, 0.74, 0.79], marks = [];
      const flat = (a, p, c, k) => a.push(p[0], p[1], p[2], c[0], c[1], c[2], k);
      const band = (a, c, u, v, r0, r1, col, k0, k1, segs = 64) => { for (let i = 0; i < segs; i++) { const q = (s, r) => add(c, add(mul(u, Math.cos((s / segs) * TAU) * r), mul(v, Math.sin((s / segs) * TAU) * r))); const [A, B, C, E] = [q(i, r0), q(i + 1, r0), q(i + 1, r1), q(i, r1)]; flat(a, A, col, k0); flat(a, B, col, k0); flat(a, C, col, k1); flat(a, A, col, k0); flat(a, C, col, k1); flat(a, E, col, k1); } };
      for (const sl of cs.slots) {
        const c = local(sl), [u, v] = across(along(sl.dir)), here = placed.get(sl.id), over = ui.hover === sl.id, a = [];
        if (here) {
          // the air: a shaft that fades in and a tip, the way it goes
          const flow = here.p.flow === 'intake' ? 1 : -1, d = mul(along(sl.dir), flow), col = flow === 1 ? ember : grey, past = here.p.aio && flow === 1 ? 0.22 : 0, on = (s) => add(c, mul(d, s + past)); // the arrow starts past the radiator
          const cone = (s0, s1, r0, r1, k0, k1) => { for (let i = 0; i < 20; i++) { const q = (j, s, r) => add(on(s), add(mul(u, Math.cos((j / 20) * TAU) * r), mul(v, Math.sin((j / 20) * TAU) * r))); const [A, B, C, E] = [q(i, s0, r0), q(i + 1, s0, r0), q(i + 1, s1, r1), q(i, s1, r1)]; flat(a, A, col, k0); flat(a, B, col, k0); flat(a, C, col, k1); flat(a, A, col, k0); flat(a, C, col, k1); flat(a, E, col, k1); } };
          cone(0.16, 0.74, 0.022, 0.022, 0, 0.75); cone(0.72, 0.98, 0.085, 0, 0.8, 0.8);
          if (layoutSelected === sl.id) for (const s of [-1, 1]) band(a, add(c, mul(d, s * 0.112)), u, v, 0.51, 0.545, ember, 1, 1);
        } else {
          band(a, c, u, v, 0, 0.48, over ? ember : grey, over ? 0.3 : 0.035, over ? 0.45 : 0.09); band(a, c, u, v, 0.485, 0.5, over ? ember : grey, over ? 1 : 0.7, over ? 1 : 0.7);
          for (const [i, j] of [[1, 1], [-1, 1], [-1, -1], [1, -1]]) band(a, add(c, add(mul(u, i * 0.4825), mul(v, j * 0.4825))), u, v, 0.028, 0.042, over ? ember : grey, 0.7, 0.7, 16);
        }
        marks.push({ p: seen(c), a, empty: !here });
        const s = toScreen(seen(c)), s2 = toScreen(seen(add(c, mul(u, FAN_R)))), s3 = toScreen(seen(add(c, mul(v, FAN_R))));
        hits.push({ slot: sl, x: s[0], y: s[1], r: Math.max(Math.hypot(s2[0] - s[0], s2[1] - s[1]), Math.hypot(s3[0] - s[0], s3[1] - s[1]), 16) });
      }
      canvas.hits = hits;
      const mark = (m, name) => ({ p: m.p, draw() {
        const mesh = upload(g, name, null, () => m.a, [3, 4]); mesh.key = NaN;
        use(g.flat, { k: 1 }); draw(mesh);
        if (m.empty) { gl.disable(gl.DEPTH_TEST); use(g.flat, { k: 0.22 }); draw(mesh); gl.enable(gl.DEPTH_TEST); } // a place behind a part is still found
      } });
      [...seeThrough, ...marks.map((m) => mark(m, 'mark'))].sort((a, b) => dist3(b.p, eye) - dist3(a.p, eye)).forEach((l) => l.draw());
      gl.depthMask(true); gl.bindVertexArray(null);
      gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4)); // waits for the picture, to know what it cost
      out.drawImage(g.canvas, 0, 0, cw, ch);
      last = performance.now();
      if (!quick) g.slow = last - start > 60;

      // which end is which
      octx.setTransform(dpr, 0, 0, dpr, 0, 0); octx.clearRect(0, 0, w, h); octx.textAlign = 'center'; octx.font = '500 13px "Geist", sans-serif'; octx.fillStyle = css('--muted');
      const spot = (p, text) => { const q = toScreen(seen(p)); return { q, text }; };
      const corners = [-x, x].flatMap((i) => [gy, y].flatMap((j) => [-z, z].map((k2) => toScreen(seen([i, j, k2])))));
      // a name that would fall on the case itself (its end is faced, or hidden behind) is left out
      const onCase = (q) => { let hi = 0; const dir = corners.map((c) => Math.atan2(c[1] - q[1], c[0] - q[0])).sort((a, b) => a - b); dir.forEach((v, i) => { const gap = (i + 1 < dir.length ? dir[i + 1] : dir[0] + TAU) - v; hi = Math.max(hi, gap); }); return hi < Math.PI; };
      const bar = canvas.parentElement.querySelector('.lookbar'), under = (q) => bar && q[1] > bar.offsetTop - 14 && q[0] < bar.offsetLeft + bar.offsetWidth + 24;
      for (const { q, text } of [spot([x + 0.55, gy + 0.1, 0], 'Front'), spot([-x - 0.55, gy + 0.1, 0], 'Rear'), spot([-x + 0.1, y + 0.4, 0], 'Top')]) if (!onCase(q) && !under(q) && (text !== 'Top' || Math.abs(cam.f[0]) < 0.93)) octx.fillText(text, q[0], q[1] + 4);
    };
    const nearest = (px, py) => canvas.hits.filter((s) => Math.hypot(s.x - px, s.y - py) < s.r * 1.3).sort((a, b) => Math.hypot(a.x - px, a.y - py) - Math.hypot(b.x - px, b.y - py))[0];
    return { render, nearest };
  }
  return { view: view3 };
})();
const layoutView = Case3D.view;

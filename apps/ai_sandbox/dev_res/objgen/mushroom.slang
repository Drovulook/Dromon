// Touffe d'amanites : pieds courbes à bulbe et anneau, chapeaux à verrues et lamelles,
// sur une motte de terre. Base en z = −0.85.
#include "procgen/objgen.slang"
#include "lib/shapes.slang"

// Un champignon : pied de `base` à `top`, chapeau de rayon R.
float mushroom(float3 p, float3 base, float3 top, float R, float open, uint seed) {
  // Sphère englobante : évite tout le détail au loin.
  float bound = length(p - 0.5 * (base + top)) - (0.5 * length(top - base) + 1.3 * R);
  if (bound > 0.15) return bound;

  // Pied : Bézier quadratique, vertical au départ.
  float3 mid = float3(lerp(base.xy, top.xy, 0.2), lerp(base.z, top.z, 0.6));
  float stemR = 0.16 * R + 0.02;
  Chain c = chainInit();
  float3 prev = base;
  float rPrev = stemR * 1.5;
  for (int i = 1; i <= 8; i++) {
    float t = float(i) / 8.0;
    float3 cur = lerp(lerp(base, mid, t), lerp(mid, top, t), t);
    float rCur = stemR * (1.0 + 0.5 * exp(-t * 5.0) - 0.15 * t);
    chainAdd(c, p, prev, cur, rPrev, rCur, t);
    prev = cur; rPrev = rCur;
  }
  float stem = c.d + 0.006 * gradientNoise3(float3(c.perp.xy * 40.0, p.z * 4.0), seed + 1u);
  stem = smin(stem, sdEllipsoid(p - base - float3(0, 0, 0.02), float3(1.0, 1.0, 1.1) * stemR * 1.9), 0.05);

  // Anneau : jupe conique ondulée sous le chapeau.
  float3 ringC = lerp(lerp(base, mid, 0.72), lerp(mid, top, 0.72), 0.72);
  float3 axis = normalize(top - mid);
  float3 rp = p - ringC;
  float rz = dot(rp, axis);
  float rrho = length(rp - axis * rz);
  float wave = 0.02 * gradientNoise3(normalize(rp) * 4.0, seed + 2u);
  // Pente forte (jupe tombante) ; 0.6 ramène la distance à ~1 près de la surface.
  float ring = max(0.6 * abs(rz + 1.4 * (rrho - stemR) + wave) - 0.010, rrho - stemR * 1.6);
  stem = smin(stem, ring, 0.02);

  // Repère du chapeau, incliné dans l'axe du pied.
  float3 tx = normalize(cross(float3(0.0, 1.0, 0.0), axis));
  float3 ty = cross(axis, tx);
  float3 l = float3(dot(p - top, tx), dot(p - top, ty), dot(p - top, axis));
  float rho = max(length(l.xy), 1e-4);
  float2 dir = l.xy / rho;
  float Rw = R * (1.0 + 0.09 * gradientNoise3(float3(dir * 1.5, 0.3), seed + 3u));

  // `open` : 0 = jeune, très bombé ; 1 = étalé.
  float H = Rw * lerp(0.95, 0.55, open);
  float outer = sdEllipsoid(l, float3(Rw, Rw, H));
  // Verrues : plaques sur le dessus.
  float3 lw = l * (3.6 / R);
  float f1 = cellF1Sq(lw + 0.25 * noiseVec(lw * 1.5, seed + 6u), seed + 4u);
  outer -= 0.045 * R * smoothstep(0.17, 0.08, f1) * smoothstep(0.1 * R, 0.3 * R, l.z);
  // Stries de la marge.
  outer += 0.006 * R * cos(atan2(l.y, l.x) * 44.0) * smoothstep(0.9, 0.99, rho / Rw);
  outer += 0.03 * R * fbm3(l * (2.0 / R), 2, seed + 5u);

  // Dessous creux, garni de lamelles.
  float inner = sdEllipsoid(l + float3(0.0, 0.0, 0.2 * R), float3(0.89 * Rw, 0.89 * Rw, H * 0.75));
  float gills = 0.5 + 0.5 * cos(atan2(l.y, l.x) * 36.0);
  inner += 0.14 * R * gills * smoothstep(0.35, 0.6, rho / Rw);
  float cap = smax(outer, -inner, 0.015);
  cap = smax(cap, -(l.z + 0.14 * R), 0.02);

  return smin(stem, cap, 0.02);
}

float density(float3 p, uint seed) {
  // Motte.
  float3 m = p - float3(0.0, 0.0, -0.86);
  float sdf = sdEllipsoid(m, float3(0.72, 0.66, 0.17)) + 0.10 * fbm3(p * 4.0, 4, seed + 50u);

  // Adulte étalé, adulte, deux moyens, un jeune.
  const float capR[5] = { 0.42, 0.29, 0.22, 0.16, 0.12 };
  const float topZ[5] = { 0.42, 0.05, -0.18, -0.42, -0.52 };
  const float open[5] = { 0.75, 0.5, 0.3, 0.1, 0.0 };
  float a0 = 6.2832 * rnd3(seed, 0u).x;
  for (int i = 0; i < 5; i++) {
    float3 r = rnd3(seed, 10u + uint(i));
    // Le grand presque au centre, les autres autour, penchés vers l'extérieur.
    float a = a0 + (i == 0 ? 3.1416 : 1.5 * float(i)) + 0.4 * (r.x - 0.5);
    float2 d = float2(cos(a), sin(a));
    float rb = i == 0 ? 0.10 : 0.26 + 0.08 * r.y;
    float rt = i == 0 ? 0.16 : 0.44 + 0.07 * r.y;
    float3 base = float3(d * rb, -0.76);
    float3 top = float3(d * rt, topZ[i] + 0.1 * (r.z - 0.5));
    sdf = smin(sdf, mushroom(p, base, top, capR[i], open[i], seed + 100u * uint(i + 1)), 0.03);
  }
  return -max(sdf, -p.z - 0.85);
}

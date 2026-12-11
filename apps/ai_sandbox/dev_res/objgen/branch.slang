// Branche morte, couchée le long de x : axe sinueux, rameaux alternés, écorce crevassée,
// extrémité épaisse cassée en échardes.
#include "procgen/objgen.slang"
#include "lib/shapes.slang"

// Axe principal, t ∈ [0, 1].
float3 mainAxis(float t, uint seed) {
  float3 r = rnd3(seed, 0u);
  float3 j = noiseVec(float3(t * 4.5, 0.3, 0.7), seed + 3u);
  return float3(lerp(-0.96, 0.9, t),
                0.17 * sin(3.4 * t + 6.28 * r.x) + 0.13 * j.y,
                0.07 * sin(3.0 * t + 6.28 * r.y) + 0.09 * j.z);
}

float mainRadius(float t) {
  return lerp(0.10, 0.009, pow(t, 0.85));
}

// Écorce : bruit étiré le long de l'axe (perp varie vite, s lentement).
float barked(Chain c, float3 axis, uint seed) {
  if (c.d > 0.08 || c.d < -0.08) return c.d;
  float amp = min(0.22 * c.r, 0.02);
  float3 u = c.perp * 24.0 + axis * c.s * 4.0;
  float groove = 1.0 - min(1.0, 3.5 * abs(gradientNoise3(u, seed + 7u)));
  return c.d + amp * groove + 0.6 * amp * gradientNoise3(u * 1.7, seed + 9u);
}

// Rameau de 5 segments, coudé, avec une brindille.
float sideBranch(float3 p, float3 start, float3 dir, float len, float r0, uint id, uint seed) {
  Chain c = chainInit();
  Chain tw = chainInit();
  float3 a = start;
  float3 d0 = dir;
  float stepLen = len / 5.0;
  for (int i = 0; i < 5; i++) {
    float3 r = rnd3(seed, id * 16u + uint(i));
    float3 b = a + dir * stepLen;
    float ra = lerp(r0, 0.007, float(i) / 5.0);
    float rb = lerp(r0, 0.007, float(i + 1) / 5.0);
    chainAdd(c, p, a, b, ra, rb, stepLen * float(i));
    // Brindilles, sauf sur les moignons.
    if (i >= 1 && i <= 3 && len > 0.2) {
      float flip = i == 2 ? -1.0 : 1.0;
      float3 td = normalize(dir + 1.3 * (rnd3(seed, id * 16u + 8u + uint(i)) - 0.5)
                            + float3(0.25, -0.8 * flip * sign(dir.y), 0.1));
      float3 m = b + td * len * 0.17;
      float rm = rb * 0.5;
      chainAdd(tw, p, b, m, rb * 0.75, rm, 0.0);
      chainAdd(tw, p, m, m + normalize(td + float3(0.6, 0.0, 0.2)) * len * 0.2, rm, 0.006, len * 0.17);
    }
    // Se redresse vers l'avant, avec des coudes.
    dir = normalize(dir + float3(0.12, 0.0, 0.0) + 0.75 * (r - 0.5));
    a = b;
  }
  return smin(barked(c, d0, seed + id), tw.d, 0.03);
}

float density(float3 p, uint seed) {
  float3 q = p + 0.018 * noiseVec(p * 5.0, seed + 1u);

  Chain c = chainInit();
  const int N = 12;
  for (int i = 0; i < N; i++) {
    float t0 = float(i) / float(N);
    float t1 = float(i + 1) / float(N);
    chainAdd(c, q, mainAxis(t0, seed), mainAxis(t1, seed), mainRadius(t0), mainRadius(t1), 1.86 * t0);
  }
  float sdf = barked(c, float3(1.0, 0.0, 0.0), seed);

  // Rameaux : alternés en y, le dernier plus court.
  const int M = 5;
  for (int k = 0; k < M; k++) {
    float3 r = rnd3(seed, 200u + uint(k));
    float t = 0.24 + 0.145 * float(k) + 0.06 * (r.x - 0.5);
    float side = ((k + int(seed & 1u)) & 1) == 0 ? 1.0 : -1.0;
    float3 start = mainAxis(t, seed);
    float3 dir = normalize(float3(0.75, side * (0.6 + 0.4 * r.y), 0.8 * (r.z - 0.35)));
    float rad = mainRadius(t);
    // Un rameau sur cinq est cassé : il n'en reste qu'un moignon.
    float len = (k == 3) ? 0.13 : lerp(0.66, 0.3, float(k) / float(M - 1));
    float d = sideBranch(q, start, dir, len, rad * 0.62, uint(k) + 1u, seed);
    sdf = smin(sdf, d, 0.05);
    // Bourrelet à l'insertion.
    sdf = smin(sdf, sdSphere(q - start - dir * rad * 0.5, rad * 0.85), 0.05);
  }

  // Cassure : échardes = bruit fin en travers, étiré en long.
  float jag = 0.10 * gradientNoise3(float3(p.x * 2.0, p.yz * 24.0), seed + 5u)
            + 0.07 * gradientNoise3(float3(p.x, p.yz * 8.0), seed + 6u);
  return -max(sdf, -p.x - 0.82 + jag);
}

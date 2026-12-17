// Forme du rocher fracturé (recettes rock, boulder_moss). À inclure après le harnais.
#pragma once
#include "lib/shapes.slang"

// SDF (négative dedans) : ellipsoïde taillé par des plans, puis écailles, strates,
// fissures et grain. Base aplatie en z ≈ −0.35.
float rockSdf(float3 p, uint seed) {
  float3 radii = float3(0.9, 0.76, 0.66) * (0.82 + 0.18 * rnd3(seed, 0u));
  float3 q = p + 0.10 * noiseVec(p * 1.3, seed + 11u);
  float sdf = sdEllipsoid(q, radii);
  if (sdf > 0.25) return sdf;

  // Pans de fracture : normales réparties en spirale de Fibonacci, puis perturbées.
  const int N = 13;
  for (int i = 0; i < N; i++) {
    float3 r = rnd3(seed, 10u + uint(i));
    float3 r2 = rnd3(seed, 50u + uint(i));
    float z = 1.0 - 2.0 * (float(i) + 0.5) / float(N);
    float a = 2.39996 * float(i) + 6.2832 * rnd3(seed, 1u).x;
    float w = sqrt(1.0 - z * z);
    float3 n = normalize(float3(w * cos(a), w * sin(a), z) + 0.8 * (r2 - 0.5));
    float support = length(radii * n);
    // Pans presque plans : déformés trois fois moins que l'ellipsoïde.
    float3 pf = lerp(p, q, 0.33);
    sdf = smax(sdf, dot(pf, n) - support * lerp(0.60, 0.86, r.x), lerp(0.015, 0.04, r.y * r.y));
  }
  // Loin de la surface : pas de détail. À tester après les plans, qui taillent profond.
  if (sdf > 0.15) return sdf;
  if (sdf < -0.2) return max(sdf, -p.z - 0.35);

  // Strates : bruit étiré dans un plan incliné.
  float3 axis = normalize(float3(rnd3(seed, 2u).xy - 0.5, 0.9));
  float s = dot(q, axis);
  float st = gradientNoise3((q - axis * s) * 1.1 + axis * s * 10.0, seed + 23u);
  // Seuil raide : des marches plutôt que des ondulations.
  sdf += 0.035 * smoothstep(-0.13, 0.13, st) * smoothstep(-0.3, 0.2, gradientNoise3(p * 1.4, seed + 24u));

  // Écailles à deux échelles ; les grandes ne couvrent qu'une partie de la roche.
  float mask = smoothstep(-0.25, 0.3, gradientNoise3(p * 1.6, seed + 29u));
  sdf += 0.07 * lerp(0.25, 1.0, mask) * (0.4 - cellF1Sq(q * 2.8, seed + 37u));
  sdf += 0.032 * lerp(1.0, 0.3, mask) * (0.4 - cellF1Sq(q * 7.5 + noiseVec(p * 4.0, seed + 5u) * 0.5, seed + 41u));

  // Fissures : sillons étroits le long de plans ondulés, interrompus par un bruit.
  for (int i = 0; i < 3; i++) {
    float3 r = rnd3(seed, 90u + uint(i));
    float3 n = normalize(r - 0.5 + 1e-3);
    float c = dot(p, n) + 0.25 * (r.x - 0.5)
            + 0.14 * gradientNoise3(p * 3.0, seed + 60u + uint(i));
    float on = smoothstep(-0.1, 0.25, gradientNoise3(p * 1.8, seed + 70u + uint(i)));
    sdf += 0.06 * on * exp(-c * c / (0.016 * 0.016));
  }

  // Usure et grain.
  sdf += 0.025 * fbm3(p * 4.0, 3, seed + 80u);
  sdf += 0.020 * fbm3(p * 15.0, 2, seed + 83u);

  return smax(sdf, -p.z - 0.35, 0.04);
}

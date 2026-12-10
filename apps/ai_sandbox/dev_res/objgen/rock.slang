// Rocher : ellipsoïde bosselé par un fBm, base aplatie (posé au sol).
#include "procgen/objgen.slang"

float density(float3 p, uint seed) {
  // Proportions propres à la graine : ±15 % par axe.
  float3 h = hash33(uint3(seed, 1u, 2u));
  float3 radii = float3(0.85, 0.7, 0.5) * (0.85 + 0.3 * h);
  float sdf = sdEllipsoid(p, radii);
  sdf += 0.12 * fbm3(p * 2.5, 5, seed);
  // Base : vide sous z = −0.3, jonction légèrement arrondie.
  sdf = smax(sdf, sdPlane(p, float3(0.0, 0.0, -1.0), 0.3), 0.05);
  return -sdf;
}

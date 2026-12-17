// Recette : aiguilles de conifère, en touches fines entrecroisées (~3 cm) sur un fond
// de rameaux sombres. Isotrope. Tailles en cm : lib/scale.slang.
#include "procgen/texgen.slang"
#include "lib/grass.slang"
#include "lib/detail.slang"
#include "lib/scale.slang"

Surface surface(float2 p, uint seed) {
  Blade a = scatterBlades(p, periodFor(2.5), 3, 1.0, 0.6, 0.10, cm(1.2), seed + 1u);
  Blade b = scatterBlades(p, periodFor(1.8), 2, 1.0, 0.6, 0.12, cm(0.7), seed + 2u);
  Blade n = a.height >= b.height ? a : b;
  // Rameaux : brindilles brunes sous les aiguilles.
  float twig = 1.0 - smoothstep(0.0, 0.06, abs(fbmR(p, periodFor(10.0), 2, 0.5, seed + 3u)));

  float height = n.height * n.cover + cm(0.3) * twig * (1.0 - n.cover);

  // Aiguilles : vert bleuté sombre ↔ vert plus jaune (pousses de l'année, au bout).
  float3 old = lerp(float3(0.05, 0.10, 0.06), float3(0.08, 0.13, 0.07), n.id.x);
  float3 young = float3(0.16, 0.24, 0.08);
  float3 needle = lerp(old, young, step(0.85, n.id.y) * n.t);
  needle *= 0.8 + 0.4 * n.id.z;
  float3 under = lerp(float3(0.03, 0.04, 0.025), float3(0.12, 0.08, 0.05), twig);
  float3 albedo = lerp(under, needle, n.cover);

  Surface s = { height, saturate(albedo) };
  return s;
}

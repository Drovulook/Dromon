// Recette : coussin de mousse. Petits dômes serrés (~3 cm) faits de brins fins, quelques
// tiges à capsule plus claires. Isotrope. Tailles en cm : lib/scale.slang.
#include "procgen/texgen.slang"
#include "lib/grass.slang"
#include "lib/detail.slang"
#include "lib/scale.slang"

Surface surface(float2 p, uint seed) {
  // Dômes : bosses rondes séparées de plis (billow inversé).
  float domes = 1.0 - billowR(p, periodFor(4.0), 3, 0.5, seed + 1u);
  float big = fbmR(p, periodFor(20.0), 3, 0.5, seed + 2u);
  // Brins : touffes de traits très fins par-dessus.
  Blade b = scatterBlades(p, periodFor(0.8), 3, 1.0, 0.6, 0.15, cm(0.25), seed + 3u);
  float grit = gradientNoiseP(p, periodFor(0.5), seed + 4u);

  float height = cm(0.9) * domes + cm(1.2) * big + b.height * b.cover + cm(0.03) * grit;

  // Vert vif au sommet des dômes, plus jaune-brun dans les plis (mousse sèche).
  float3 albedo = lerp(float3(0.10, 0.11, 0.04), float3(0.16, 0.24, 0.05), saturate(domes * 1.3 - 0.1));
  albedo *= 0.85 + 0.3 * b.id.x * b.cover;
  albedo *= 1.0 + 0.1 * grit;
  albedo = lerp(albedo, float3(0.22, 0.20, 0.08), 0.5 * smoothstep(0.15, 0.35, big));
  // Capsules : rares points brun-orangé.
  float cap = step(0.985, hash33(uint3(uint2(p * 2048.0) / 6u, seed + 5u)).x);
  albedo = lerp(albedo, float3(0.22, 0.16, 0.07), 0.6 * cap);
  height += cm(0.3) * cap;

  Surface s = { height, saturate(albedo) };
  return s;
}

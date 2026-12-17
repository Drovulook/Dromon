// Recette : feuillage de feuillu vu de près, feuilles lobées ~7 cm superposées. Partagée
// par les matériaux de feuilles (chêne, bouleau…) : la teinte vient de leur albédo.
// Isotrope. Tailles en cm : lib/scale.slang.
#include "procgen/texgen.slang"
#include "lib/leaves.slang"
#include "lib/detail.slang"
#include "lib/scale.slang"

Surface surface(float2 p, uint seed) {
  // Deux couches : grandes feuilles par-dessus, petites dessous (comble les trous).
  Leaf a = scatterLeaves(p, periodFor(6.0), 2, 0.6, 0.5, 2.5, cm(1.5), seed + 1u);
  Leaf b = scatterLeaves(p, periodFor(4.0), 2, 0.6, 0.5, 0.0, cm(0.9), seed + 2u);
  Leaf l = a.height >= b.height ? a : b;
  float grain = gradientNoiseP(p, periodFor(0.6), seed + 3u);

  float height = l.height;
  // Nervure en creux et nervures secondaires obliques.
  float vein = 1.0 - smoothstep(0.0, 0.08, l.s);
  float side = 1.0 - smoothstep(0.0, 0.12, abs(frac(3.0 * (l.u - 0.8 * l.s)) - 0.5) * 2.0 - 0.85);
  height -= cm(0.08) * vein + cm(0.03) * side * (1.0 - vein);
  height += cm(0.02) * grain;

  // Teinte par feuille : vert franc ↔ jaune-vert ↔ vert sombre, quelques feuilles brunies.
  float3 green = lerp(float3(0.07, 0.17, 0.05), float3(0.14, 0.23, 0.05), l.id.x);
  green *= 0.75 + 0.5 * l.id.z;
  green = lerp(green, float3(0.18, 0.17, 0.06), step(0.97, l.id.y));
  // Limbe plus clair vers le bord, nervure claire.
  green *= 0.92 + 0.12 * l.s;
  green = lerp(green, green * 1.5 + 0.02, 0.6 * vein);
  green *= 1.0 + 0.06 * grain;
  // Trous entre les feuilles : feuillage profond, brun-vert sombre.
  float3 albedo = l.height > 0.0 ? green : float3(0.05, 0.06, 0.03);

  Surface s = { height, saturate(albedo) };
  return s;
}

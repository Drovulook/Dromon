// Recette : écorce de bouleau. Blanc crème, lenticelles en tirets horizontaux, plaques
// noires, lambeaux qui pèlent (bord rosé). ⚠ Orientée : tirets le long de l'axe x de la
// tuile, à garder horizontaux sur un tronc vertical (projection triplanaire).
// Tailles en cm : lib/scale.slang.
#include "procgen/texgen.slang"
#include "lib/detail.slang"
#include "lib/scale.slang"

// Bruit étiré : `stretch` fois plus fin en y qu'en x (entier → reste périodique).
float stretched(float2 p, int period, int stretch, uint seed) {
  return gradientNoiseP(frac(float2(p.x, p.y * float(stretch))), period, seed);
}

Surface surface(float2 p, uint seed) {
  float2 w = cm(1.5) * float2(fbmR(p, periodFor(12.0), 2, 0.5, seed + 1u),
                              fbmR(p, periodFor(12.0), 2, 0.5, seed + 2u));
  float2 wp = frac(p + w);

  // Lenticelles : tirets ~4 cm × 0,7 cm, et petits ~1,5 cm.
  float len1 = smoothstep(0.55, 0.7, stretched(wp, periodFor(5.0), 6, seed + 3u));
  float len2 = smoothstep(0.6, 0.72, stretched(wp, periodFor(2.0), 4, seed + 4u));
  float lent = max(len1, 0.7 * len2);
  // Plaques noires : grandes taches étirées, bord déchiqueté.
  float patchN = fbmR(frac(float2(wp.x, wp.y * 3.0)), periodFor(25.0), 5, 0.6, seed + 5u);
  float blk = smoothstep(0.30, 0.34, patchN);
  // Lambeaux : gradins horizontaux, bord du lambeau rosé et relevé.
  float peelN = 3.0 * fbmR(frac(float2(wp.x, wp.y * 4.0)), periodFor(30.0), 4, 0.55, seed + 6u) + 6.0;
  float peel = ledges(peelN, 0.08);
  float edge = smoothstep(0.88, 0.97, frac(peelN));
  float grit = gradientNoiseP(p, periodFor(0.8), seed + 7u);
  float smudge = fbmR(p, periodFor(15.0), 4, 0.55, seed + 8u);

  float height = cm(0.15) * peel - cm(0.2) * lent - cm(0.3) * blk + cm(0.03) * grit;

  float3 albedo = float3(0.80, 0.78, 0.72) * (0.92 + 0.15 * smudge) * (1.0 + 0.05 * grit);
  albedo = lerp(albedo, float3(0.70, 0.52, 0.42), 0.6 * edge);       // bord des lambeaux
  albedo = lerp(albedo, float3(0.55, 0.54, 0.50), smoothstep(0.1, 0.35, smudge) * 0.4); // gris
  albedo = lerp(albedo, float3(0.10, 0.09, 0.085), lent);
  albedo = lerp(albedo, float3(0.06, 0.055, 0.05) * (1.0 + 0.4 * grit), blk);

  Surface s = { height, saturate(albedo) };
  return s;
}

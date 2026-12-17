// Briques de feuillages : feuilles ovales superposées, vues de dessus.
#pragma once
#include "procgen/lib/texgen.slang"
#include "lib/wrap.slang"

// Feuille visible en un point (la plus haute de celles qui le couvrent).
struct Leaf {
  float height; // unités de tuile, 0 hors feuille
  float3 id;    // aléas propres à la feuille (teinte…)
  float u;      // le long de la feuille : −1 pétiole → +1 pointe
  float s;      // 0 sur la nervure → 1 au bord
};

// `count` feuilles par cellule (`period` par côté), direction aléatoire. len : demi-
// longueur max en cellules (≤ 0.6, parcours 3×3) ; width : demi-largeur / demi-longueur ;
// lobes : nombre de lobes par côté (0 = bord lisse) ; lift : hauteur max (unités de tuile).
Leaf scatterLeaves(float2 p, int period, int count, float len, float width, float lobes,
                   float lift, uint seed) {
  float2 x = p * float(period);
  int2 i = int2(floor(x));
  float2 f = x - floor(x);
  Leaf l = { 0.0, float3(0.0), 0.0, 1.0 };
  for (int y = -1; y <= 1; y++) {
    for (int xo = -1; xo <= 1; xo++) {
      for (int k = 0; k < count; k++) {
        int2 o = int2(xo, y);
        uint2 c = wrapCellSafe(i + o, period);
        uint sk = seed + uint(k) * 0x3C6Fu;
        float3 h = hash33(uint3(c, sk));
        float3 id = hash33(uint3(c, sk + 0x9E37u));
        float3 sh = hash33(uint3(c, sk + 0x51EDu));
        float2 d = f - (float2(o) + 0.5 + (h.xy - 0.5) * 0.9);
        float a = sh.y * 6.2831853;
        float ca = cos(a), sa = sin(a);
        float2 q = float2(ca * d.x + sa * d.y, -sa * d.x + ca * d.y);
        float L = len * (0.7 + 0.3 * sh.x);
        float u = q.x / L;
        if (abs(u) >= 1.0) continue;
        // Contour : ovale, plus large côté pétiole, pointe effilée, lobes éventuels.
        float halfW = width * L * sqrt(1.0 - u * u) * (1.0 - 0.25 * u);
        if (lobes > 0.0) halfW *= 0.75 + 0.25 * cos(3.14159 * lobes * (u + 1.0));
        // Nervure légèrement courbe.
        float centre = (sh.z - 0.5) * 0.3 * L * (1.0 - u * u);
        float s = abs(q.y - centre) / max(halfW, 1e-4);
        if (s >= 1.0) continue;
        // Couche propre à la feuille, inclinée le long de son axe, limbe bombé.
        float height = lift * (0.55 * h.z + 0.25 * (0.5 + 0.5 * u * (id.y - 0.5) * 2.0)
                               + 0.2 * (1.0 - s * s));
        if (height > l.height) {
          l.height = height;
          l.id = id;
          l.u = u;
          l.s = s;
        }
      }
    }
  }
  return l;
}

// Fonctions communes aux recettes. À inclure APRÈS le harnais (`procgen/objgen.slang`).
#pragma once

// Aléa d'indice `i` propre à la graine, dans [0, 1]³.
float3 rnd3(uint seed, uint i) {
  return hash33(uint3(seed, i, 77u));
}

float3 noiseVec(float3 p, uint seed) {
  return float3(gradientNoise3(p, seed), gradientNoise3(p, seed + 17u),
                gradientNoise3(p, seed + 31u));
}

// Carré de la distance au point le plus proche (un point par cellule unité). `c − F1²`
// donne des écailles concaves séparées par des arêtes vives.
float cellF1Sq(float3 p, uint seed) {
  int3 i = int3(floor(p));
  float3 f = p - floor(p);
  float best = 8.0;
  for (int z = -1; z <= 1; z++)
    for (int y = -1; y <= 1; y++)
      for (int x = -1; x <= 1; x++) {
        int3 o = int3(x, y, z);
        float3 v = float3(o) + hash33(uint3(i + o) + seedOffset(seed)) - f;
        best = min(best, dot(v, v));
      }
  return best;
}

// Suite de capsules à rayon variable. Garde, pour le segment le plus proche, de quoi
// texturer le long de l'axe.
struct Chain {
  float d;     // distance signée
  float3 perp; // du point de l'axe le plus proche vers p
  float s;     // abscisse curviligne
  float r;     // rayon local
};

Chain chainInit() {
  Chain c;
  c.d = 1e3; c.perp = float3(0.0); c.s = 0.0; c.r = 0.0;
  return c;
}

// Écorce, dans [−0.6, 1.6] env. : sillons alignés sur `axis` (direction du rameau).
// Un sillon suit les zéros du bruit ; sa largeur ≈ 0.45 / `freq`, qui doit rester
// au-dessus de ~2 cellules (4 / res) pour que la grille le voie.
float barkDisp(Chain c, float3 axis, float freq, uint seed) {
  float3 u = c.perp * freq + axis * c.s * 2.5;
  float groove = 1.0 - smoothstep(0.0, 0.3, abs(gradientNoise3(u, seed)));
  return groove + 0.6 * gradientNoise3(u * 1.7, seed + 2u);
}

// Masse de feuillage : bosses (F1² − moyenne = dômes convexes) à deux échelles, plus un
// grain fin étiré vers le bas (feuilles et aiguilles pendent). `s` : taille des grosses
// touffes.
float foliageDisp(float3 p, float s, uint seed) {
  float d = 0.45 * s * (cellF1Sq(p / s, seed) - 0.25);
  d += 0.18 * s * (cellF1Sq(p * (2.6 / s), seed + 3u) - 0.25);
  d += 0.012 * gradientNoise3(p * float3(32.0, 32.0, 10.0), seed + 5u);
  return d;
}

// Bouquet de feuilles (SDF) centré en `c`, de rayon ~R : petit noyau + `n` rameaux
// feuillés aplatis qui rayonnent, inclinés vers le haut (les feuilles font face à la
// lumière). Contour feuilleté, pas de dôme. `id` : indice propre au bouquet.
// Épaisseur d'un rameau ≈ 0.2 R : garder R ≳ 10 cellules (40 / res).
float leafCluster(float3 p, float3 c, float R, uint seed, uint id, int n) {
  float3 v = p - c;
  float dv = length(v);
  if (dv > 1.7 * R) return dv - 1.5 * R; // minorant : rien ne dépasse 1.5 R
  float d = sdEllipsoid(v, float3(0.6, 0.6, 0.45) * R);
  for (int j = 0; j < 16; j++) {
    if (j >= n) break;
    float3 h = hash33(uint3(seed, id, 1000u + uint(j)));
    float3 h2 = hash33(uint3(seed, id, 2000u + uint(j)));
    // Direction : surtout vers l'extérieur et le haut (z ∈ [−0.4, 0.9] : jamais vertical).
    float z = lerp(-0.4, 0.9, h.x);
    float a = 6.2831853 * h.y;
    float w = sqrt(1.0 - z * z);
    float3 dir = float3(w * cos(a), w * sin(a), z);
    // Plan du rameau : vers le haut, tourné au hasard autour de son axe (désordre).
    float3 up = normalize(float3(0, 0, 1) + 0.9 * (h2 - 0.5));
    float3 nrm = normalize(up - dir * dot(up, dir) + 1e-4);
    float3 bi = cross(dir, nrm);
    float3 lv = v - dir * R * lerp(0.55, 0.85, h.z);
    float3 l = float3(dot(lv, dir), dot(lv, bi), dot(lv, nrm));
    float L = R * lerp(0.32, 0.5, h2.x);
    d = min(d, sdEllipsoid(l, float3(L, 0.65 * L, 0.28 * L)));
  }
  return d;
}

// Bouquet de feuilles (SDF) en plaques : noyau + `n` plaques plates, lobées et gauchies,
// réparties dans le volume (surtout près de la surface), presque horizontales, qui se
// chevauchent comme des étages de feuilles. Contour feuilleté sans « doigts »
// (≠ leafCluster). SDF déformée (lobes) : approchée, suffit au maillage. Épaisseur d'une plaque
// ≈ 0.12 R : garder R ≳ 17 cellules (70 / res).
float leafDiscs(float3 p, float3 c, float R, uint seed, uint id, int n) {
  float3 v = p - c;
  float dv = length(v);
  if (dv > 1.9 * R) return dv - 1.7 * R; // minorant : rien ne dépasse 1.7 R (lobes)
  float d = sdEllipsoid(v, float3(0.6, 0.6, 0.45) * R);
  for (int j = 0; j < 20; j++) {
    if (j >= n) break;
    float3 h = hash33(uint3(seed, id, 3000u + uint(j)));
    float3 h2 = hash33(uint3(seed, id, 4000u + uint(j)));
    float z = lerp(-0.5, 1.0, h.x);
    float a = 6.2831853 * h.y;
    float w = sqrt(1.0 - z * z);
    float3 pos = float3(w * cos(a), w * sin(a), z * 0.8) * R * lerp(0.45, 0.85, h.z);
    // Normale vers le haut, inclinée au hasard (jamais à plus de ~60°).
    float3 nrm = normalize(float3(0, 0, 1) + 1.1 * (h2 - 0.5));
    float3 t1 = normalize(cross(nrm, float3(1, 0, 0) + 0.3 * h2.zxy));
    float3 t2 = cross(nrm, t1);
    float3 lv = v - pos;
    float3 l = float3(dot(lv, t1), dot(lv, t2), dot(lv, nrm));
    float s = R * lerp(0.32, 0.45, h2.x);
    // Contour lobé : rayon modulé par deux sinusoïdes de l'angle (∈ [0.5, 1.5]).
    float ang = atan2(l.y, l.x);
    float lob = 1.0 + 0.3 * sin(3.0 * ang + 6.28 * h.x) + 0.2 * sin(5.0 * ang + 6.28 * h2.z);
    l.xy /= lob;
    // Gauchie : bords relevés ou retombants.
    l.z += lerp(-0.6, 0.6, h2.z) * dot(l.xy, l.xy) / s;
    d = min(d, sdEllipsoid(l, float3(s, s * lerp(0.7, 1.0, h2.y), 0.12 * R)));
  }
  return d;
}

void chainAdd(inout Chain c, float3 p, float3 a, float3 b, float ra, float rb, float s0) {
  float3 ab = b - a;
  float t = saturate(dot(p - a, ab) / dot(ab, ab));
  float3 v = p - (a + ab * t);
  float r = lerp(ra, rb, t);
  float d = length(v) - r;
  if (d < c.d) {
    c.d = d; c.perp = v; c.s = s0 + t * length(ab); c.r = r;
  }
}

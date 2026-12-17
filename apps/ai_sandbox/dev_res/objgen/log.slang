// Tronc couché : axe selon x, légèrement arqué. Bout scié en −x (cernes), bout cassé en
// échardes en +x, chicots de branches, plaques d'écorce tombées. Sol en z = GROUND.
// Matériaux : écorce, bois mort (sans écorce), mousse (dessus), cœur et aubier (bouts).
#include "procgen/objgen.slang"
#include "lib/shapes.slang"

static const float GROUND = -0.19;

struct Log {
  float body;  // SDF du tronc et des chicots, écorce comprise
  float ends;  // SDF des bouts (scié, cassé) : l'emporte sur `body` sur les faces de bout
  float bare;  // 1 = écorce tombée
  float depth; // ≈ body (< 0 dedans) : écorce, aubier, cœur sur les bouts
  float up;    // composante verticale de la normale du cylindre, [−1, 1]
  float stub;  // 1 sur les chicots
};

Log fallenLog(float3 p, uint seed) {
  float3 r0 = rnd3(seed, 0u);
  float3 q = p + 0.012 * noiseVec(p * 3.0, seed + 1u);
  // Axe : bombé vers le haut au milieu, léger S dans le plan horizontal.
  float2 c = float2(0.04 * sin(1.7 * q.x + 6.28 * r0.x), 0.025 * (1.0 - q.x * q.x));
  float2 v = q.yz - c;
  float rho = max(length(v), 1e-4);
  float2 dir = v / rho;
  // Rayon : s'amincit vers le bout cassé, bosses lentes.
  float R = lerp(0.20, 0.16, saturate(0.5 * q.x + 0.5))
          + 0.012 * gradientNoise3(float3(q.x * 3.0, dir * 1.5), seed + 2u);
  float side = rho - R;

  // Écorce tombée par plaques : surface enfoncée de l'épaisseur de l'écorce.
  float bareN = gradientNoise3(q * float3(2.0, 4.0, 4.0), seed + 3u);
  float bare = smoothstep(0.12, 0.2, bareN);
  if (abs(side) < 0.06) {
    // Sillons le long du tronc (comme la souche), absents là où le bois est nu.
    float3 u = float3(dir * 7.0, q.x * 2.4);
    float g1 = 1.0 - min(1.0, 4.0 * abs(gradientNoise3(u, seed + 5u)));
    float g2 = 1.0 - min(1.0, 4.0 * abs(gradientNoise3(u * 1.9 + 3.7, seed + 6u)));
    side += (1.0 - bare) * (0.012 * g1 + 0.006 * g2);
    // Bois nu : fentes fines le long des fibres.
    float3 w = float3(dir * 14.0, q.x * 1.5);
    side += 0.014 * bare + bare * 0.006 * (1.0 - smoothstep(0.0, 0.15, abs(gradientNoise3(w, seed + 7u))));
  }

  // Chicots : courtes branches cassées.
  float stubs = 1e3;
  for (int i = 0; i < 3; i++) {
    float3 r = rnd3(seed, 20u + uint(i));
    float x = lerp(-0.6, 0.6, (float(i) + r.x) / 3.0);
    float az = lerp(-1.2, 1.2, r.y) + (r.z > 0.7 ? 3.14 : 0.0); // surtout vers le haut
    float3 d = normalize(float3(0.4 * (r.z - 0.5), sin(az), cos(az)));
    float3 a = float3(x, c.x, c.y);
    Chain st = chainInit();
    chainAdd(st, q, a, a + d * lerp(0.26, 0.36, r.x), 0.05, 0.03, 0.0);
    stubs = min(stubs, st.d);
  }
  float body = smin(side, stubs, 0.05);

  // ── Bouts ──
  // Cassé (+x) : échardes de longueurs variées, plus longues au cœur.
  // Arêtes vives (1 − |bruit|) : pointes fines plutôt que bosses.
  float fib = 1.0 - abs(gradientNoise3(float3(v * 22.0, 0.5), seed + 8u));
  float spl = fib * fib * fib + 0.5 * gradientNoise3(float3(v * 5.0, 1.5), seed + 9u);
  float xBroken = 0.76 + 0.16 * max(0.0, spl) * lerp(1.0, 0.5, smoothstep(0.08, 0.2, rho));
  // Scié (−x) : plan un peu biais, cernes en sillons.
  float rr = rho + 0.02 * gradientNoise3(float3(v * 4.0, 2.5), seed + 10u);
  float rings = 0.003 * pow(0.5 + 0.5 * cos(rr * 120.0), 6.0);
  float xSaw = 0.90 + 0.04 * v.x + rings;
  float ends = max(q.x - xBroken, -q.x - xSaw);

  Log l;
  l.body = body;
  l.ends = ends;
  l.bare = bare;
  l.depth = side + 0.015 * gradientNoise3(float3(v * 6.0, 3.5), seed + 11u);
  l.up = dir.y;
  l.stub = smoothstep(0.02, -0.02, stubs - side);
  return l;
}

float density(float3 p, uint seed) {
  Log l = fallenLog(p, seed);
  return -max(smax(l.body, l.ends, 0.01), GROUND - p.z);
}

MaterialMix materials(float3 p, uint seed) {
  Log l = fallenLog(p, seed);
  float endFace = smoothstep(-0.01, 0.01, l.ends - l.body);
  endFace *= smoothstep(-0.02, -0.035, l.depth); // liseré d'écorce sur les bouts
  float heart = smoothstep(-0.09, -0.11, l.depth);
  // Mousse sur le dessus, en coulées qui descendent par endroits sur les flancs.
  float mossN = gradientNoise3(p * 4.0, seed + 30u) + 0.5 * gradientNoise3(p * 11.0, seed + 31u);
  float moss = smoothstep(0.55, 0.75, l.up + 0.6 * mossN) * (1.0 - endFace);
  // Plaques séparées par de l'écorce nue ; à peine sur les chicots.
  moss *= smoothstep(-0.05, 0.15, gradientNoise3(p * float3(2.5, 5.0, 5.0), seed + 32u));
  moss *= 1.0 - 0.8 * l.stub;
  float side = (1.0 - endFace) * (1.0 - moss);
  MaterialMix m = {};
  m.add(MAT_BARK, side * (1.0 - l.bare));
  m.add(MAT_DEADWOOD, side * l.bare);
  m.add(MAT_MOSS, moss);
  m.add(MAT_HEARTWOOD, endFace * heart);
  m.add(MAT_SAPWOOD, endFace * (1.0 - heart));
  return m;
}

// Rocher fracturé : ellipsoïde taillé par des plans, puis écailles, strates, fissures et
// grain. Base aplatie en z ≈ −0.35. Forme : lib/rock.slang.
#include "procgen/objgen.slang"
#include "lib/rock.slang"

float density(float3 p, uint seed) {
  return -rockSdf(p, seed);
}

//! Table de permutation de `noise::SuperSimplex`, reproduite pour le GPU.
//!
//! La crate la garde privée. On refait sa construction (`PermutationTable::new`) avec les
//! mêmes appels et les mêmes versions de `rand` / `rand_xorshift` (épinglées dans
//! `Cargo.toml`) : même graine → même table → même bruit sur GPU que sur CPU.

use rand::SeedableRng;
use rand::seq::SliceRandom;
use rand_xorshift::XorShiftRng;

pub const PERMUTATION_SIZE: usize = 256;

/// Table que `noise::SuperSimplex::new(seed)` utilise : 0..255 mélangés selon `seed`.
pub fn permutation_table(seed: u32) -> [u8; PERMUTATION_SIZE] {
    // Graine du générateur, comme la crate : octet 0 à 1, puis `seed` en petit-boutiste
    // dans les octets 4..16 (trois fois).
    let mut bytes = [0u8; 16];
    bytes[0] = 1;
    for i in 1..4 {
        bytes[i * 4..i * 4 + 4].copy_from_slice(&seed.to_le_bytes());
    }
    let mut rng = XorShiftRng::from_seed(bytes);
    let mut table: [u8; PERMUTATION_SIZE] = std::array::from_fn(|i| i as u8);
    table.shuffle(&mut rng);
    table
}

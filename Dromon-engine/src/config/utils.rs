//! Règles communes aux fichiers de config et aux noms reçus par commande.

/// Nom d'asset (texture, recette, modèle 3D), utilisé comme nom de dossier ou de fichier :
/// rien qui puisse en sortir (`/`, `..`).
pub fn is_valid_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

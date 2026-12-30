use anyhow::Result;
use glam::{IVec2, Vec3};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::{
    World,
    app::{
        engine::{
            renderer::{
                gpu_memory::staging_ring::StagingRing,
                render_resources::{MaterialBuffer, MeshData, WorldMaps},
                world::{
                    terrain::{
                        Terrain, arenas::TerrainArenas, culling::VisibleSet,
                        draw_buffers::DrawBuffers, gpu_terrain_mesher::GpuTerrainMesher,
                        graveyard::Graveyard, loaded_mask::LoadedMask, mesh_queue::MeshQueue,
                        meshes::InstalledChunks,
                    },
                    water::Water,
                },
            },
            rendering_context::RenderingContext,
            terrain_generation::{
                CHUNK_SIZE, ChunkStore, ChunkStreamer, LodFocus, LodGrid, MacroMap, MeshCache,
                ShownLods, TerrainSnapshot, TerrainSource, macro_map_cache,
                macro_map_export_dir,
            },
        },
        logger::Logger,
    },
    config::{
        DebugConfig, MaterialRulesConfig, MaterialsConfig, TerrainRenderParams, WorldGenConfig,
    },
    profile,
};

impl World {
    /// Crée le terrain de la scène. Appelée par la scène dans `setup`. Rend la main
    /// aussitôt : les chunks sont maillés en fond et apparaissent au fil des frames.
    /// En mode lookdev (`debug.ron`), pose un sol plat à la place et garde `config` pour
    /// la sortie du mode.
    pub fn generate_terrain(&mut self, config: &WorldGenConfig) -> Result<()> {
        if self.config.debug.lookdev.enabled {
            self.lookdev_world_gen = Some(config.clone());
            return self.setup_lookdev();
        }
        // Terrain survolé : grande boîte d'ombre qui suit la caméra (`render.ron`).
        self.light.shadow = self.config.render.shadow.terrain.clone();

        // Avant `new_terrain`, qui part de la position de la caméra.
        self.bound_camera(
            Some(world_radius(config)),
            self.config.debug.camera_unbounded,
        );
        let terrain = self.new_terrain(config, None)?;
        self.water = Some(Water::new(
            self.context.clone(),
            terrain.source.clone(),
            config.macro_.world.sea_level as f32,
            world_radius(config),
            self.water_distance(),
            &self.config.render.water,
            self.config.environment.water,
        )?);
        self.world_maps = Some(WorldMaps::new(
            self.context.clone(),
            &self.rrm.texture_handler,
            &self.descriptor_handler,
            terrain.source.macro_map(),
            terrain.loaded_mask_size(),
            self.frames_in_flight,
        )?);
        self.gpu_terrain_mesher = Some(GpuTerrainMesher::new(
            &self.context,
            self.descriptor_handler.world_maps_descriptor_set_layout,
            config,
            terrain.source.macro_map().shape(),
            self.static_buffers.marching_cubes_tables.clone(),
        )?);
        self.ensure_materials()?;
        self.terrain = Some(terrain);
        Ok(())
    }

    /// Crée la table des matériaux si elle n'existe pas encore : terrain et objets
    /// générés la lisent. Gardée ensuite, lookdev compris (`hot_reload_materials` la tient
    /// à jour) ; envoyée au GPU par `initialize`.
    pub(crate) fn ensure_materials(&mut self) -> Result<()> {
        if self.materials.is_none() {
            self.materials = Some(MaterialBuffer::new(
                self.context.clone(),
                &self.rrm.texture_handler,
                &self.descriptor_handler,
                &self.config.materials,
            )?);
        }
        Ok(())
    }

    /// Hot reload `Terrain` et `MacroMap` : un terrain neuf remplace l'ancien. Il repart
    /// de zéro, cache de meshes compris : les clés du cache ne contiennent pas les
    /// réglages, un mesh de l'ancien terrain y passerait pour valide.
    ///
    /// La carte macro est relue depuis son cache disque, ou recalculée (et le cache
    /// réécrit) si la config macro a changé — **bloquant** le temps du calcul. Les cartes
    /// du monde ne sont reconstruites que si elle a changé, ou si la portée de chargement
    /// change la taille du masque. La table des matériaux est gardée.
    pub(crate) fn regenerate_terrain(&mut self, config: &WorldGenConfig) -> Result<()> {
        // Lookdev actif : pas de terrain, seule la config gardée pour la sortie change.
        if let Some(world_gen) = self.lookdev_world_gen.as_mut() {
            *world_gen = config.clone();
            return Ok(());
        }
        let macro_changed = self
            .terrain
            .as_ref()
            .is_none_or(|old| old.world_gen.macro_ != config.macro_);
        // Le monde a pu rétrécir.
        self.bound_camera(
            Some(world_radius(config)),
            self.config.debug.camera_unbounded,
        );
        // Les frames en vol dessinent peut-être encore l'ancien terrain et lisent les cartes
        // du monde.
        unsafe { self.context.device.device_wait_idle()? };
        // Ses arènes et son ring passent au nouveau, sans réallocation (3 Gio de VRAM en
        // double sinon) ; le reste est détruit ici. Ses workers encore en vol s'arrêtent
        // au premier envoi vers son canal fermé. Échec plus bas → plus de terrain.
        let reused = self.terrain.take().map(|old| {
            let Terrain { arenas, staging, .. } = old;
            ReusedBuffers { arenas, staging }
        });
        let mut terrain = self.new_terrain(config, reused)?;
        match self.world_maps.as_mut() {
            Some(world_maps)
                if macro_changed || world_maps.loaded_mask_size() != terrain.loaded_mask_size() =>
            {
                // Masque neuf, à zéro comme celui du nouveau terrain.
                world_maps.hot_reload(
                    &self.rrm.texture_handler,
                    &self.descriptor_handler,
                    terrain.source.macro_map(),
                    terrain.loaded_mask_size(),
                )?;
            }
            // Le GPU garde le masque de l'ancien terrain : on envoie celui, vide, du nouveau.
            _ => terrain.loaded_mask.force_upload(),
        }
        // GPU déjà attendu plus haut : aucune frame ne lit les anciens réglages.
        if let Some(gpu_terrain_mesher) = self.gpu_terrain_mesher.as_mut() {
            gpu_terrain_mesher.hot_reload(config, terrain.source.macro_map().shape())?;
        }
        let water_distance = self.water_distance();
        if let Some(water) = self.water.as_mut() {
            water.hot_reload_terrain(
                terrain.source.clone(),
                config.macro_.world.sea_level as f32,
                world_radius(config),
                water_distance,
                &self.config.render.water,
            );
        }
        self.terrain = Some(terrain);
        Ok(())
    }

    /// Limites de la caméra : le disque du monde, sauf `unbounded`. Une caméra dehors
    /// (pose de départ, monde rétréci, limites réactivées) est ramenée au bord.
    pub(crate) fn bound_camera(&mut self, world_radius: Option<f32>, unbounded: bool) {
        if self.camera.set_bounds(world_radius, unbounded) {
            self.logger.warn("caméra hors du monde : ramenée au bord");
        }
    }

    /// Rayon du monde, `None` sans terrain.
    pub(crate) fn world_radius(&self) -> Option<f32> {
        self.terrain
            .as_ref()
            .map(|terrain| world_radius(&terrain.world_gen))
    }

    fn new_terrain(
        &self,
        config: &WorldGenConfig,
        reused: Option<ReusedBuffers>,
    ) -> Result<Terrain> {
        Terrain::new(
            config,
            &self.config.materials,
            &self.config.material_rules,
            &self.config.render.terrain,
            &self.config.debug,
            self.camera.position,
            self.context.clone(),
            self.logger.clone(),
            self.frames_in_flight,
            reused,
        )
    }

    /// Au-delà, plus aucun chunk chargé : nœuds d'eau rejetés d'office. La coupure fine
    /// suit le masque des chunks installés (`Terrain::take_loaded_mask`).
    fn water_distance(&self) -> f32 {
        let params = &self.config.render.terrain;
        (params.load_radius_chunks as f32 + params.unload_margin_chunks) * CHUNK_SIZE as f32
    }
}

/// Buffers GPU d'un terrain remplacé, repris par le suivant (cf. `regenerate_terrain`).
struct ReusedBuffers {
    arenas: TerrainArenas,
    staging: StagingRing,
}

/// Rayon du monde, en unités monde.
fn world_radius(config: &WorldGenConfig) -> f32 {
    (config.macro_.world.radius_chunks as usize * CHUNK_SIZE) as f32
}

/// Écrit les PNG de la carte macro dans [`macro_map_export_dir`] sur un thread à part
/// (~2 s en release) : le jeu continue pendant ce temps. La carte, immuable, est lue
/// via l'`Arc` du `TerrainSource`, sans copie.
///
/// Rechargements rapprochés : les exports passent un par un (deux écritures du même
/// fichier en même temps le corrompraient), et un export doublé par un plus récent
/// avant d'avoir commencé est abandonné. Les PNG finissent donc toujours sur la
/// dernière carte.
fn export_macro_pngs(source: Arc<TerrainSource>, logger: Arc<Logger>) {
    static LOCK: Mutex<()> = Mutex::new(());
    static LATEST: AtomicU64 = AtomicU64::new(0);
    let id = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        // Un export précédent a paniqué : le verrou est « empoisonné », sans gravité ici.
        let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if LATEST.load(Ordering::SeqCst) != id {
            return;
        }
        let start = Instant::now();
        let dir = macro_map_export_dir();
        match source.macro_map().export_pngs(&dir) {
            Ok(_) => logger.info(&format!(
                "PNG de la carte macro écrits dans {} en {:.1} s",
                dir.display(),
                start.elapsed().as_secs_f32()
            )),
            Err(e) => logger.warn(&format!("export PNG de la carte macro : {e:#}")),
        }
    });
}

impl Terrain {
    /// Crée le monde et lance le maillage en fond de la fenêtre chargée initiale : le
    /// terrain rend la main vide, ses meshes apparaissent au fil des frames suivantes.
    fn new(
        config: &WorldGenConfig,
        materials: &MaterialsConfig,
        material_rules: &MaterialRulesConfig,
        params: &TerrainRenderParams,
        debug: &DebugConfig,
        camera_position: Vec3,
        context: Arc<RenderingContext>,
        logger: Arc<Logger>,
        frames_in_flight: u64,
        reused: Option<ReusedBuffers>,
    ) -> Result<Terrain> {
        profile!();

        // Buffers GPU : repris de l'ancien terrain et vidés, ou créés.
        let upload_budget = params.upload_budget_mb as u64 * 1024 * 1024;
        let new_ring = || StagingRing::new(context.clone(), upload_budget, frames_in_flight);
        let (arenas, staging) = match reused {
            Some(ReusedBuffers {
                mut arenas,
                mut staging,
            }) => {
                arenas.clear();
                if staging.frame_budget() == upload_budget {
                    staging.clear();
                } else {
                    staging = new_ring()?;
                }
                (arenas, staging)
            }
            None => (TerrainArenas::new(&context)?, new_ring()?),
        };

        // Relue depuis le cache (cf. exemple `macro_map`), recalculée s'il est périmé.
        let (macro_map, rebuilt) = MacroMap::load_or_build(config, &macro_map_cache())?;
        let source = Arc::new(TerrainSource::new(
            config,
            materials,
            material_rules,
            macro_map,
        )?);
        // Relue du cache, la carte est celle des PNG déjà écrits : rien à exporter.
        if rebuilt {
            export_macro_pngs(source.clone(), logger.clone());
        }

        // Altitude moyenne du relief : plan de référence de la composante verticale du
        //    LOD. Mesurée une seule fois — le relief ne bouge pas.
        let reference_z = source.mean_terrain_height();

        // Fenêtre chargée initiale et ses LOD (distance horizontale ET verticale au
        //    point de vue de départ, équilibrés 2:1 — cf. `LodGrid::rebalance`).
        let focus = LodFocus::new(camera_position, reference_z);
        let streamer = ChunkStreamer::new(source.world(), params, focus);
        let grid = streamer.grid();

        // Vue figée du terrain : le relief plus les édits du moment (aucun ici, mais la
        // génération initiale suit le même chemin que le re-maillage).
        let store = ChunkStore::default();
        let snapshot = TerrainSnapshot::new(&source, &store, debug.mesh, params.lod.max_lod());

        // Aucun maillage ici : le monde se construit en fond, frame après frame, pendant
        //    que le jeu tourne. Du plus proche au plus lointain de la caméra, pour que le
        //    terrain apparaisse en cercles concentriques autour du joueur.
        let mesh_cache = MeshCache::new(params.mesh_cache_mb * 1024 * 1024);
        let mesh_queue = MeshQueue::new(grid, focus, snapshot);

        Ok(Terrain {
            loading_since: Some(Instant::now()),
            last_report: Instant::now(),
            world_gen: config.clone(),
            source,
            store,
            chunks: InstalledChunks::new(),
            arenas,
            shown: ShownLods::default(),
            // Fenêtre : disque de rayon `portée + marge` chunks, soit au plus
            // ⌈2·rayon⌉ + 1 chunks sur un axe.
            loaded_mask: LoadedMask::new(
                (2.0 * (params.load_radius_chunks as f32 + params.unload_margin_chunks)).ceil()
                    as u32
                    + 1,
            ),
            streamer,
            reference_z,
            mesh_cache,
            mesh_queue,
            staging,
            pending_uploads: Vec::new(),
            graveyard: Graveyard::new(frames_in_flight),
            visible: VisibleSet::default(),
            draws: DrawBuffers::new(context.clone(), frames_in_flight as usize),
            max_lod: params.lod.max_lod(),
            debug: debug.clone(),
            context,
            logger,
        })
    }
}

/// Stats terrain → onglet « world » du CLI, un enregistrement par niveau.
///
/// Sert de contrôle du gain LOD : on s'attend à avg(L1) ≈ avg(L0)/4 et avg(L2) ≈
/// avg(L0)/16 (la nappe est 2D : doubler le pas quadruple l'aire couverte par cellule).
/// Un peu au-dessus du ÷4 idéal en pratique — le quad de fond et les parois de bord ne
/// rétrécissent pas.
pub(super) fn log_terrain_stats(
    logger: &Logger,
    grid: &LodGrid,
    meshed: &[(IVec2, Arc<MeshData>)],
    max_lod: u8,
) {
    let levels = max_lod as usize + 1;
    let mut chunks_per = vec![0usize; levels];
    let mut verts_per = vec![0usize; levels];
    for (coord, data) in meshed {
        let lod = grid.lod(*coord) as usize;
        chunks_per[lod] += 1;
        verts_per[lod] += data.vertices.len();
    }

    // 1er enregistrement : résumé en clair (sans séparateur de champ) — le CLI l'affiche
    // tel quel, et c'est la seule trace lisible quand le moteur tourne sans CLI (le
    // logger écrit alors le message sur stderr).
    let total_chunks: usize = chunks_per.iter().sum();
    let total_verts: usize = verts_per.iter().sum();
    let mut records = vec![format!(
        "Terrain : {total_chunks} chunks, {total_verts} sommets"
    )];
    records
        .extend((0..levels).map(|l| format!("{l}\u{1f}{}\u{1f}{}", chunks_per[l], verts_per[l])));
    logger.world(&records.join("\u{1e}"));
}
